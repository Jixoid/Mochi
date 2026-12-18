// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::{Attribute, Data, DeriveInput, Expr, Fields, LitStr, parse_macro_input};


/// Implements `mochi_reflect::Reflect`.
///
/// Supports structs with named fields, single-field tuple structs (reflected as their inner value) and enums whose
/// variants are all unit variants. Structs need `Default`: fields missing from a value keep their default.
///
/// Field attributes: `#[reflect(skip)]`, `#[reflect(hidden)]`, `#[reflect(color)]`, `#[reflect(label = "...")]`,
/// `#[reflect(range(min, max))]`, `#[reflect(step = x)]`. Doc comments become the field's tooltip.
#[proc_macro_derive(Reflect, attributes(reflect))]
pub fn derive_reflect(input: TokenStream) -> TokenStream {
	let input = parse_macro_input!(input as DeriveInput);
	expand_reflect(&input, &quote!(::mochi_reflect))
		.unwrap_or_else(syn::Error::into_compile_error)
		.into()
}

/// Implements `mochi_ecs::Component` and `mochi_reflect::Reflect` (see `Reflect` for the supported shapes).
///
/// `#[component(name = "...")]` sets the stable name used in scene files; it defaults to the type name.
#[proc_macro_derive(Component, attributes(reflect, component))]
pub fn derive_component(input: TokenStream) -> TokenStream {
	let input = parse_macro_input!(input as DeriveInput);
	expand_component(&input).unwrap_or_else(syn::Error::into_compile_error).into()
}


fn expand_component(input: &DeriveInput) -> syn::Result<TokenStream2> {
	let reflect = expand_reflect(input, &quote!(::mochi_ecs::reflect))?;
	let ident = &input.ident;
	let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

	let mut name = LitStr::new(&ident.to_string(), ident.span());
	for attr in input.attrs.iter().filter(|a| a.path().is_ident("component")) {
		attr.parse_nested_meta(|meta| {
			if meta.path.is_ident("name") {
				name = meta.value()?.parse()?;
				Ok(())
			} else {
				Err(meta.error("unknown component attribute, expected `name`"))
			}
		})?;
	}

	Ok(quote! {
		#reflect

		impl #impl_generics ::mochi_ecs::Component for #ident #ty_generics #where_clause {
			const NAME: &'static str = #name;
		}
	})
}

fn expand_reflect(input: &DeriveInput, krate: &TokenStream2) -> syn::Result<TokenStream2> {
	match &input.data {
		Data::Struct(data) => match &data.fields {
			Fields::Named(fields) => expand_struct(input, krate, fields.named.iter().collect()),
			Fields::Unnamed(fields) if fields.unnamed.len() == 1 => expand_newtype(input, krate),
			_ => Err(syn::Error::new_spanned(
				&input.ident,
				"Reflect supports structs with named fields or exactly one unnamed field",
			)),
		},
		Data::Enum(data) => expand_enum(input, krate, data),
		Data::Union(_) => Err(syn::Error::new_spanned(&input.ident, "Reflect does not support unions")),
	}
}


#[derive(Default)]
struct FieldOpts {
	skip: bool,
	hidden: bool,
	color: bool,
	label: Option<LitStr>,
	range: Option<(Expr, Expr)>,
	step: Option<Expr>,
}

fn field_opts(attrs: &[Attribute]) -> syn::Result<FieldOpts> {
	let mut opts = FieldOpts::default();
	for attr in attrs.iter().filter(|a| a.path().is_ident("reflect")) {
		attr.parse_nested_meta(|meta| {
			if meta.path.is_ident("skip") {
				opts.skip = true;
			} else if meta.path.is_ident("hidden") {
				opts.hidden = true;
			} else if meta.path.is_ident("color") {
				opts.color = true;
			} else if meta.path.is_ident("label") {
				opts.label = Some(meta.value()?.parse()?);
			} else if meta.path.is_ident("step") {
				opts.step = Some(meta.value()?.parse()?);
			} else if meta.path.is_ident("range") {
				let content;
				syn::parenthesized!(content in meta.input);
				let min: Expr = content.parse()?;
				content.parse::<syn::Token![,]>()?;
				let max: Expr = content.parse()?;
				opts.range = Some((min, max));
			} else {
				return Err(meta.error("unknown reflect attribute, expected skip, hidden, color, label, range or step"));
			}
			Ok(())
		})?;
	}
	Ok(opts)
}

fn doc_string(attrs: &[Attribute]) -> Option<String> {
	let lines: Vec<String> = attrs
		.iter()
		.filter(|a| a.path().is_ident("doc"))
		.filter_map(|a| match &a.meta {
			syn::Meta::NameValue(nv) => match &nv.value {
				Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(s), .. }) => Some(s.value().trim().to_string()),
				_ => None,
			},
			_ => None,
		})
		.collect();
	(!lines.is_empty()).then(|| lines.join("\n"))
}

fn opt_str(s: Option<String>) -> TokenStream2 {
	match s {
		Some(s) => quote!(::core::option::Option::Some(#s)),
		None => quote!(::core::option::Option::None),
	}
}


fn expand_struct(input: &DeriveInput, krate: &TokenStream2, fields: Vec<&syn::Field>) -> syn::Result<TokenStream2> {
	let ident = &input.ident;
	let name = ident.to_string();
	let doc = opt_str(doc_string(&input.attrs));
	let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

	let mut infos = Vec::new();
	let mut to_values = Vec::new();
	let mut applies = Vec::new();
	for field in fields {
		let opts = field_opts(&field.attrs)?;
		if opts.skip {
			continue;
		}
		let fident = field.ident.as_ref().expect("named field");
		let fname = fident.to_string();
		let fname = fname.strip_prefix("r#").unwrap_or(&fname).to_string();
		let ty = &field.ty;

		let label = match &opts.label {
			Some(l) => quote!(::core::option::Option::Some(#l)),
			None => quote!(::core::option::Option::None),
		};
		let fdoc = opt_str(doc_string(&field.attrs));
		let range = match &opts.range {
			Some((min, max)) => quote!(::core::option::Option::Some(((#min) as f64, (#max) as f64))),
			None => quote!(::core::option::Option::None),
		};
		let step = match &opts.step {
			Some(s) => quote!(::core::option::Option::Some((#s) as f64)),
			None => quote!(::core::option::Option::None),
		};
		let hidden = opts.hidden;
		let color = opts.color;

		infos.push(quote! {
			#krate::FieldInfo {
				name: #fname,
				ty: <#ty as #krate::Reflect>::type_info(),
				attrs: #krate::FieldAttrs {
					label: #label,
					doc: #fdoc,
					range: #range,
					step: #step,
					color: #color,
					hidden: #hidden,
				},
			}
		});
		to_values.push(quote! {
			(::std::string::String::from(#fname), #krate::Reflect::to_value(&self.#fident))
		});
		applies.push(quote! {
			#fname => #krate::Reflect::apply(&mut self.#fident, value).map_err(|e| e.in_field(#fname))?,
		});
	}

	Ok(quote! {
		impl #impl_generics #krate::Reflect for #ident #ty_generics #where_clause {
			fn type_info() -> #krate::TypeInfo {
				#krate::TypeInfo::Struct(#krate::StructInfo {
					name: #name,
					doc: #doc,
					fields: ::std::vec![#(#infos),*],
				})
			}

			fn to_value(&self) -> #krate::Value {
				#krate::Value::Struct(::std::vec![#(#to_values),*])
			}

			fn from_value(value: &#krate::Value) -> ::core::result::Result<Self, #krate::ReflectError> {
				let mut this = <Self as ::core::default::Default>::default();
				#krate::Reflect::apply(&mut this, value)?;
				::core::result::Result::Ok(this)
			}

			fn apply(&mut self, value: &#krate::Value) -> ::core::result::Result<(), #krate::ReflectError> {
				let #krate::Value::Struct(entries) = value else {
					return ::core::result::Result::Err(#krate::ReflectError::mismatch("struct", value));
				};
				for (name, value) in entries {
					match name.as_str() {
						#(#applies)*
						_ => {}
					}
				}
				::core::result::Result::Ok(())
			}
		}
	})
}

fn expand_newtype(input: &DeriveInput, krate: &TokenStream2) -> syn::Result<TokenStream2> {
	let ident = &input.ident;
	let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
	let Data::Struct(data) = &input.data else { unreachable!() };
	let inner = &data.fields.iter().next().expect("one field").ty;

	Ok(quote! {
		impl #impl_generics #krate::Reflect for #ident #ty_generics #where_clause {
			fn type_info() -> #krate::TypeInfo {
				<#inner as #krate::Reflect>::type_info()
			}

			fn to_value(&self) -> #krate::Value {
				#krate::Reflect::to_value(&self.0)
			}

			fn from_value(value: &#krate::Value) -> ::core::result::Result<Self, #krate::ReflectError> {
				<#inner as #krate::Reflect>::from_value(value).map(Self)
			}

			fn apply(&mut self, value: &#krate::Value) -> ::core::result::Result<(), #krate::ReflectError> {
				#krate::Reflect::apply(&mut self.0, value)
			}
		}
	})
}

fn expand_enum(input: &DeriveInput, krate: &TokenStream2, data: &syn::DataEnum) -> syn::Result<TokenStream2> {
	let ident = &input.ident;
	let name = ident.to_string();
	let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

	let mut infos = Vec::new();
	let mut to_arms = Vec::new();
	let mut from_arms = Vec::new();
	for variant in &data.variants {
		if !matches!(variant.fields, Fields::Unit) {
			return Err(syn::Error::new_spanned(variant, "Reflect only supports enums with unit variants"));
		}
		let vident = &variant.ident;
		let vname = vident.to_string();
		let vdoc = opt_str(doc_string(&variant.attrs));
		infos.push(quote!(#krate::VariantInfo { name: #vname, doc: #vdoc }));
		to_arms.push(quote!(Self::#vident => #vname,));
		from_arms.push(quote!(#vname => ::core::result::Result::Ok(Self::#vident),));
	}
	if infos.is_empty() {
		return Err(syn::Error::new(Span::call_site(), "Reflect needs at least one enum variant"));
	}

	Ok(quote! {
		impl #impl_generics #krate::Reflect for #ident #ty_generics #where_clause {
			fn type_info() -> #krate::TypeInfo {
				#krate::TypeInfo::Enum(#krate::EnumInfo {
					name: #name,
					variants: ::std::vec![#(#infos),*],
				})
			}

			fn to_value(&self) -> #krate::Value {
				let name = match self {
					#(#to_arms)*
				};
				#krate::Value::Enum(::std::string::String::from(name))
			}

			fn from_value(value: &#krate::Value) -> ::core::result::Result<Self, #krate::ReflectError> {
				let #krate::Value::Enum(variant) = value else {
					return ::core::result::Result::Err(#krate::ReflectError::mismatch("enum", value));
				};
				match variant.as_str() {
					#(#from_arms)*
					other => ::core::result::Result::Err(#krate::ReflectError::UnknownVariant {
						ty: #name,
						variant: ::std::string::String::from(other),
					}),
				}
			}
		}
	})
}
