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
/// Supports structs with named fields, unit structs, single-field tuple structs (reflected as their inner value) and
/// enums whose variants are unit variants or have named fields. Structs need `Default`, and so do the field types of
/// enum variants: fields missing from a value keep their default.
///
/// Field attributes: `#[reflect(skip)]`, `#[reflect(hidden)]`, `#[reflect(color)]`, `#[reflect(label = "...")]`,
/// `#[reflect(range(min, max))]`, `#[reflect(step = x)]`, `#[reflect(asset)]` / `#[reflect(asset = "ext")]` (a project
/// file path, optionally limited to one extension). Doc comments become the field's tooltip.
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
/// `#[component(category = "...")]` is the group that Studio offers it in, `#[component(scene_setting)]` makes it a
/// setting of the whole scene. The doc comment is its description in Studio.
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
	let mut category = LitStr::new("Other", ident.span());
	let mut scene_setting = false;
	for attr in input.attrs.iter().filter(|a| a.path().is_ident("component")) {
		attr.parse_nested_meta(|meta| {
			if meta.path.is_ident("name") {
				name = meta.value()?.parse()?;
				Ok(())
			} else if meta.path.is_ident("category") {
				category = meta.value()?.parse()?;
				Ok(())
			} else if meta.path.is_ident("scene_setting") {
				scene_setting = true;
				Ok(())
			} else {
				Err(meta.error("unknown component attribute, expected `name`, `category` or `scene_setting`"))
			}
		})?;
	}

	let about = doc_string(&input.attrs).unwrap_or_default();

	Ok(quote! {
		#reflect

		impl #impl_generics ::mochi_ecs::Component for #ident #ty_generics #where_clause {
			const NAME: &'static str = #name;
			const CATEGORY: &'static str = #category;
			const ABOUT: &'static str = #about;
			const SCENE_SETTING: bool = #scene_setting;
		}
	})
}

fn expand_reflect(input: &DeriveInput, krate: &TokenStream2) -> syn::Result<TokenStream2> {
	match &input.data {
		Data::Struct(data) => match &data.fields {
			Fields::Named(fields) => expand_struct(input, krate, fields.named.iter().collect()),
			Fields::Unit => expand_unit(input, krate),
			Fields::Unnamed(fields) if fields.unnamed.len() == 1 => expand_newtype(input, krate),
			Fields::Unnamed(_) => Err(syn::Error::new_spanned(
				&input.ident,
				"Reflect supports structs with named fields, unit structs or exactly one unnamed field",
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
	asset: Option<LitStr>,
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
			} else if meta.path.is_ident("asset") {
				opts.asset = Some(if meta.input.peek(syn::Token![=]) {
					meta.value()?.parse()?
				} else {
					LitStr::new("", Span::call_site())
				});
			} else if meta.path.is_ident("range") {
				let content;
				syn::parenthesized!(content in meta.input);
				let min: Expr = content.parse()?;
				content.parse::<syn::Token![,]>()?;
				let max: Expr = content.parse()?;
				opts.range = Some((min, max));
			} else {
				return Err(meta.error("unknown reflect attribute, expected skip, hidden, color, label, range, step or asset"));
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

fn opt_tokens<T>(v: Option<T>, wrap: impl Fn(&T) -> TokenStream2) -> TokenStream2 {
	match v {
		Some(v) => {
			let inner = wrap(&v);
			quote!(::core::option::Option::Some(#inner))
		}
		None => quote!(::core::option::Option::None),
	}
}


/// A reflected field: its `FieldInfo`, and how to read and apply it given an expression for the field place.
struct ReflectedField {
	ident: syn::Ident,
	name: String,
	info: TokenStream2,
}

fn reflected_fields<'a>(krate: &TokenStream2, fields: impl Iterator<Item = &'a syn::Field>) -> syn::Result<(Vec<ReflectedField>, Vec<syn::Ident>)> {
	let mut out = Vec::new();
	let mut skipped = Vec::new();
	for field in fields {
		let opts = field_opts(&field.attrs)?;
		let ident = field.ident.clone().expect("named field");
		if opts.skip {
			skipped.push(ident);
			continue;
		}
		let name = ident.to_string();
		let name = name.strip_prefix("r#").unwrap_or(&name).to_string();
		let ty = &field.ty;

		let label = opt_tokens(opts.label, |l| quote!(#l));
		let doc = opt_str(doc_string(&field.attrs));
		let range = opt_tokens(opts.range, |(min, max)| quote!(((#min) as f64, (#max) as f64)));
		let step = opt_tokens(opts.step, |s| quote!((#s) as f64));
		let asset = opt_tokens(opts.asset, |a| quote!(#a));
		let hidden = opts.hidden;
		let color = opts.color;

		let info = quote! {
			#krate::FieldInfo {
				name: #name,
				ty: <#ty as #krate::Reflect>::type_info(),
				attrs: #krate::FieldAttrs {
					label: #label,
					doc: #doc,
					range: #range,
					step: #step,
					color: #color,
					hidden: #hidden,
					asset: #asset,
				},
			}
		};
		out.push(ReflectedField { ident, name, info });
	}
	Ok((out, skipped))
}


fn expand_struct(input: &DeriveInput, krate: &TokenStream2, fields: Vec<&syn::Field>) -> syn::Result<TokenStream2> {
	let ident = &input.ident;
	let name = ident.to_string();
	let doc = opt_str(doc_string(&input.attrs));
	let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

	let (fields, _) = reflected_fields(krate, fields.into_iter())?;
	let infos = fields.iter().map(|f| &f.info);
	let to_values = fields.iter().map(|f| {
		let (fident, fname) = (&f.ident, &f.name);
		quote!((::std::string::String::from(#fname), #krate::Reflect::to_value(&self.#fident)))
	});
	let applies = fields.iter().map(|f| {
		let (fident, fname) = (&f.ident, &f.name);
		quote!(#fname => #krate::Reflect::apply(&mut self.#fident, value).map_err(|e| e.in_field(#fname))?,)
	});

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

fn expand_unit(input: &DeriveInput, krate: &TokenStream2) -> syn::Result<TokenStream2> {
	let ident = &input.ident;
	let name = ident.to_string();
	let doc = opt_str(doc_string(&input.attrs));
	let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

	Ok(quote! {
		impl #impl_generics #krate::Reflect for #ident #ty_generics #where_clause {
			fn type_info() -> #krate::TypeInfo {
				#krate::TypeInfo::Struct(#krate::StructInfo {
					name: #name,
					doc: #doc,
					fields: ::std::vec::Vec::new(),
				})
			}

			fn to_value(&self) -> #krate::Value {
				#krate::Value::Struct(::std::vec::Vec::new())
			}

			fn from_value(value: &#krate::Value) -> ::core::result::Result<Self, #krate::ReflectError> {
				match value {
					#krate::Value::Struct(_) | #krate::Value::None => ::core::result::Result::Ok(Self),
					other => ::core::result::Result::Err(#krate::ReflectError::mismatch("struct", other)),
				}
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
	let mut unit_arms = Vec::new();
	let mut data_arms = Vec::new();
	let mut apply_arms = Vec::new();
	for variant in &data.variants {
		let vident = &variant.ident;
		let vname = vident.to_string();
		let vdoc = opt_str(doc_string(&variant.attrs));
		match &variant.fields {
			Fields::Unit => {
				infos.push(quote!(#krate::VariantInfo { name: #vname, doc: #vdoc, fields: ::std::vec::Vec::new() }));
				to_arms.push(quote!(Self::#vident => #krate::Value::Enum(::std::string::String::from(#vname)),));
				unit_arms.push(quote!(#vname => ::core::result::Result::Ok(Self::#vident),));
			}
			Fields::Named(named) => {
				let (fields, skipped) = reflected_fields(krate, named.named.iter())?;
				let finfos = fields.iter().map(|f| &f.info);
				infos.push(quote!(#krate::VariantInfo { name: #vname, doc: #vdoc, fields: ::std::vec![#(#finfos),*] }));

				let idents: Vec<_> = fields.iter().map(|f| &f.ident).collect();
				let names: Vec<_> = fields.iter().map(|f| &f.name).collect();
				to_arms.push(quote! {
					Self::#vident { #(#idents,)* .. } => #krate::Value::Variant(
						::std::string::String::from(#vname),
						::std::vec![#((::std::string::String::from(#names), #krate::Reflect::to_value(#idents))),*],
					),
				});
				let field_applies = quote! {
					for (name, value) in entries {
						match name.as_str() {
							#(#names => #krate::Reflect::apply(#idents, value).map_err(|e| e.in_field(#names))?,)*
							_ => {}
						}
					}
				};
				let all: Vec<_> = idents.iter().copied().chain(skipped.iter()).collect();
				let build = quote! {{
					#(let mut #all = ::core::default::Default::default();)*
					{
						#(let #idents = &mut #idents;)*
						#field_applies
					}
					::core::result::Result::Ok(Self::#vident { #(#all),* })
				}};
				unit_arms.push(quote!(#vname => { let entries: &[(::std::string::String, #krate::Value)] = &[]; #build }));
				data_arms.push(quote!(#vname => #build));
				apply_arms.push(quote! {
					(Self::#vident { #(#idents,)* .. }, #krate::Value::Variant(variant, entries)) if variant == #vname => {
						#field_applies
						return ::core::result::Result::Ok(());
					}
				});
			}
			Fields::Unnamed(_) => {
				return Err(syn::Error::new_spanned(variant, "Reflect supports unit variants and variants with named fields"));
			}
		}
	}
	if infos.is_empty() {
		return Err(syn::Error::new(Span::call_site(), "Reflect needs at least one enum variant"));
	}

	let unknown = quote! {
		other => ::core::result::Result::Err(#krate::ReflectError::UnknownVariant {
			ty: #name,
			variant: ::std::string::String::from(other),
		}),
	};

	Ok(quote! {
		impl #impl_generics #krate::Reflect for #ident #ty_generics #where_clause {
			fn type_info() -> #krate::TypeInfo {
				#krate::TypeInfo::Enum(#krate::EnumInfo {
					name: #name,
					variants: ::std::vec![#(#infos),*],
				})
			}

			fn to_value(&self) -> #krate::Value {
				match self {
					#(#to_arms)*
				}
			}

			#[allow(unused_variables, unused_mut, clippy::match_single_binding)]
			fn from_value(value: &#krate::Value) -> ::core::result::Result<Self, #krate::ReflectError> {
				match value {
					// `None` in text is the empty value, so it also selects a variant named `None`.
					#krate::Value::None => match "None" {
						#(#unit_arms)*
						#unknown
					},
					#krate::Value::Enum(variant) => match variant.as_str() {
						#(#unit_arms)*
						#unknown
					},
					#krate::Value::Variant(variant, entries) => match variant.as_str() {
						#(#data_arms)*
						#unknown
					},
					other => ::core::result::Result::Err(#krate::ReflectError::mismatch("enum", other)),
				}
			}

			#[allow(unreachable_code)]
			fn apply(&mut self, value: &#krate::Value) -> ::core::result::Result<(), #krate::ReflectError> {
				match (&mut *self, value) {
					#(#apply_arms)*
					_ => {}
				}
				*self = Self::from_value(value)?;
				::core::result::Result::Ok(())
			}
		}
	})
}
