// SPDX-License-Identifier: MPL-2.0
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright Kadir Aydın


use super::*;
use super::primitive::apply_material_overrides;
use super::texture::*;


pub(super) fn cook_gltf(
	canon_root: &Path,
	gltf_path: &Path,
	raw: &RawAsset,
	compression: TextureCompression,
	writer: &mut MAssetWriter,
	ext_tex_cache: &mut HashMap<PathBuf, u32>,
) -> Result<(), RawAssetError> {
	validate_gltf_external_uris(canon_root, gltf_path)?;

	let gltf_dir = gltf_path.parent().unwrap_or(canon_root);
	let (document, buffers, images) = gltf::import(gltf_path).map_err(|e| RawAssetError::Gltf(e.to_string()))?;

	let signs = raw.forward.axis_signs();
	let turn = |v: [f32; 3]| [v[0] * signs[0], v[1] * signs[1], v[2] * signs[2]];
	let turn_tangent = |t: [f32; 4]| [t[0] * signs[0], t[1] * signs[1], t[2] * signs[2], t[3]];
	// Conjugating a rotation by a 180° turn about Y keeps its angle and turns its axis.
	let turn_quat = |q: [f32; 4]| [q[0] * signs[0], q[1] * signs[1], q[2] * signs[2], q[3]];

	// Exporters sometimes list the same file once per material; cook each file once.
	let canon_img: Vec<usize> = {
		let mut first_by_uri: HashMap<&str, usize> = HashMap::new();
		document
			.images()
			.map(|img| match img.source() {
				gltf::image::Source::Uri { uri, .. } => *first_by_uri.entry(uri).or_insert(img.index()),
				gltf::image::Source::View { .. } => img.index(),
			})
			.collect()
	};

	// Materyal ve dokuları çıkar (ORM dokularını cook zamanında birleştir, yalnızca kullanılan dokuları yaz)
	let mut uploaded_tex: HashMap<(usize, bool), u32> = HashMap::new();
	let mut get_or_push_tex = |writer: &mut MAssetWriter, img_idx: usize, srgb: bool| -> u32 {
		let img_idx = canon_img[img_idx];
		if let Some(&id) = uploaded_tex.get(&(img_idx, srgb)) {
			return id;
		}
		let img = &images[img_idx];
		let rgba = gltf_image_to_rgba8(img);
		let id = push_rgba_texture(
			writer,
			format!("tex_{img_idx}"),
			img.width,
			img.height,
			srgb,
			&rgba,
			raw.options.generate_mipmaps,
			compression,
		);
		uploaded_tex.insert((img_idx, srgb), id);
		id
	};

	let mut orm_cache: HashMap<(Option<usize>, Option<usize>), u32> = HashMap::new();
	let mut materials: Vec<MaterialDesc> = Vec::new();
	for (i, mat) in document.materials().enumerate() {
		let pbr = mat.pbr_metallic_roughness();
		let alpha_mode = match mat.alpha_mode() {
			gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
			gltf::material::AlphaMode::Mask => AlphaMode::Mask,
			gltf::material::AlphaMode::Blend => AlphaMode::Blend,
		};
		let alpha_cutoff = match alpha_mode {
			AlphaMode::Mask => mat.alpha_cutoff().unwrap_or(0.5),
			_ => 0.0,
		};

		let base_color_texture = pbr
			.base_color_texture()
			.map(|t| get_or_push_tex(writer, t.texture().source().index(), true));
		let normal_texture = mat
			.normal_texture()
			.map(|t| get_or_push_tex(writer, t.texture().source().index(), false));
		let emissive_texture = mat
			.emissive_texture()
			.map(|t| get_or_push_tex(writer, t.texture().source().index(), true));

		let occ_idx = mat.occlusion_texture().map(|t| canon_img[t.texture().source().index()]);
		let mr_idx = pbr.metallic_roughness_texture().map(|t| canon_img[t.texture().source().index()]);

		// ORM paketleme: R = Occlusion (yoksa 255), G = Roughness (yoksa 255), B = Metallic (yoksa 255)
		let orm_texture = match (occ_idx, mr_idx) {
			(None, None) => None,
			(Some(o), Some(m)) if o == m => Some(get_or_push_tex(writer, o, false)),
			key @ (occ_opt, mr_opt) => {
				if let Some(&id) = orm_cache.get(&key) {
					Some(id)
				} else {
					let (w, h, combined) = build_orm_rgba8(occ_opt.map(|idx| &images[idx]), mr_opt.map(|idx| &images[idx]));
					let id = push_rgba_texture(
						writer,
						format!("orm_{i}"),
						w,
						h,
						false,
						&combined,
						raw.options.generate_mipmaps,
						compression,
					);
					orm_cache.insert(key, id);
					Some(id)
				}
			}
		};

		let mut emissive = mat.emissive_factor();
		if emissive_texture.is_some() && emissive == [0.0, 0.0, 0.0] {
			emissive = [1.0, 1.0, 1.0];
		}

		materials.push(MaterialDesc {
			name: mat.name().map(str::to_string).unwrap_or_else(|| format!("material_{i}")),
			base_color: pbr.base_color_factor(),
			roughness: pbr.roughness_factor(),
			metallic: pbr.metallic_factor(),
			emissive,
			alpha_mode,
			alpha_cutoff,
			double_sided: mat.double_sided(),
			base_color_texture,
			normal_texture,
			metallic_roughness_texture: orm_texture,
			occlusion_texture: None,
			emissive_texture,
			shader_asset: None,
		});
	}

	if materials.is_empty() {
		materials.push(MaterialDesc {
			name: "Default".into(),
			..Default::default()
		});
	}

	// RON içindeki materyal override'larını uygula
	apply_material_overrides(
		canon_root,
		gltf_dir,
		&raw.materials,
		&mut materials,
		raw.options.generate_mipmaps,
		compression,
		writer,
		ext_tex_cache,
	)?;
	for mat in materials {
		writer.add_material(mat);
	}

	// Submesh'leri çıkar (mesh_index -> [submesh_indices])
	let mut mesh_to_submeshes: HashMap<usize, Vec<u32>> = HashMap::new();
	for mesh in document.meshes() {
		let mesh_name = mesh.name().unwrap_or("");
		if raw.exclude_meshes.iter().any(|ex| ex == mesh_name) {
			continue;
		}

		let mut sub_indices = Vec::new();
		for (prim_idx, prim) in mesh.primitives().enumerate() {
			let reader = prim.reader(|b| Some(&buffers[b.index()]));
			let Some(pos_iter) = reader.read_positions() else {
				continue;
			};

			let raw_positions: Vec<[f32; 3]> = pos_iter.map(|p| turn(p.map(|c| c * raw.scale))).collect();
			let vcount = raw_positions.len();
			if vcount == 0 {
				continue;
			}

			let normals: Vec<[f32; 3]> = reader
				.read_normals()
				.map(|it| it.map(turn).collect())
				.unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; vcount]);

			let uv0s: Vec<[f32; 2]> = reader
				.read_tex_coords(0)
				.map(|it| it.into_f32().collect())
				.unwrap_or_else(|| vec![[0.0, 0.0]; vcount]);

			let indices: Vec<u32> = reader
				.read_indices()
				.map(|it| it.into_u32().collect())
				.unwrap_or_else(|| (0..vcount as u32).collect());

			let tangents: Vec<[f32; 4]> = reader.read_tangents().map(|it| it.map(turn_tangent).collect()).unwrap_or_else(|| {
				if raw.options.generate_tangents {
					compute_tangents(&raw_positions, &normals, &uv0s, &indices)
				} else {
					vec![[1.0, 0.0, 0.0, 1.0]; vcount]
				}
			});

			let uv1s: Option<Vec<VertexUv1>> = reader
				.read_tex_coords(1)
				.map(|it| it.into_f32().map(|uv1| VertexUv1 { uv1 }).collect());

			let colors: Vec<[u8; 4]> = reader
				.read_colors(0)
				.map(|it| it.into_rgba_u8().collect())
				.unwrap_or_else(|| vec![[255, 255, 255, 255]; vcount]);

			let skin: Option<Vec<VertexSkin>> = match (reader.read_joints(0), reader.read_weights(0)) {
				(Some(j_iter), Some(w_iter)) => {
					let joints: Vec<[u16; 4]> = j_iter.into_u16().collect();
					let weights: Vec<[f32; 4]> = w_iter.into_f32().collect();
					Some(
						joints
							.into_iter()
							.zip(weights)
							.map(|(j, w)| VertexSkin {
								joints: j,
								weights: pack_weights_u8(w),
							})
							.collect(),
					)
				}
				_ => None,
			};

			let gpu_positions: Vec<Position> = raw_positions.into_iter().map(|pos| Position { pos }).collect();
			let gpu_attrs: Vec<VertexAttr> = (0..vcount)
				.map(|i| VertexAttr {
					normal_oct: encode_oct_snorm16(normals[i]),
					tangent_oct: encode_oct_snorm16([tangents[i][0], tangents[i][1], tangents[i][2]]),
					uv: uv0s[i],
					color: colors[i],
				})
				.collect();

			let sub_name = if mesh_name.is_empty() {
				format!("mesh_{}_{}", mesh.index(), prim_idx)
			} else if mesh.primitives().len() == 1 {
				mesh_name.to_string()
			} else {
				format!("{mesh_name}_{prim_idx}")
			};

			let material_index = prim.material().index().unwrap_or(0) as u32;
			let sub_idx = writer.add_submesh(SubmeshInput {
				name: &sub_name,
				material_index,
				positions: &gpu_positions,
				attributes: &gpu_attrs,
				uv1: uv1s.as_deref(),
				skin: skin.as_deref(),
				indices: &indices,
			});
			sub_indices.push(sub_idx);
		}

		mesh_to_submeshes.insert(mesh.index(), sub_indices);
	}

	// Node hiyerarşisi
	let mut parent_map: HashMap<usize, u32> = HashMap::new();
	for node in document.nodes() {
		for child in node.children() {
			parent_map.insert(child.index(), node.index() as u32);
		}
	}

	for node in document.nodes() {
		let (t, r, s) = node.transform().decomposed();
		let submesh_indices = node
			.mesh()
			.and_then(|m| mesh_to_submeshes.get(&m.index()).cloned())
			.unwrap_or_default();

		writer.add_node(NodeDesc {
			name: node.name().map(str::to_string).unwrap_or_else(|| format!("node_{}", node.index())),
			parent: parent_map.get(&node.index()).copied(),
			translation: turn(t.map(|c| c * raw.scale)),
			rotation: turn_quat(r),
			scale: s,
			submesh_indices,
			skin_index: node.skin().map(|sk| sk.index() as u32),
		});
	}

	// Skin'ler
	for skin in document.skins() {
		let joint_node_indices: Vec<u32> = skin.joints().map(|j| j.index() as u32).collect();
		let reader = skin.reader(|b| Some(&buffers[b.index()]));
		let ibms: Vec<[[f32; 4]; 3]> = reader
			.read_inverse_bind_matrices()
			.map(|it| {
				it.map(|m| {
					// glTF sütun-büyük 4x4 -> satır-büyük 3x4
					// R * M * R^-1 with R = diag(signs): the turn is a similarity transform of the whole rig
					std::array::from_fn(|r| {
						[
							m[0][r] * signs[r] * signs[0],
							m[1][r] * signs[r] * signs[1],
							m[2][r] * signs[r] * signs[2],
							m[3][r] * raw.scale * signs[r],
						]
					})
				})
				.collect()
			})
			.unwrap_or_else(|| vec![[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]; joint_node_indices.len()]);

		writer.add_skin(
			skin.name().map(str::to_string).unwrap_or_else(|| format!("skin_{}", skin.index())),
			joint_node_indices,
			&ibms,
		);
	}

	// Animasyonlar
	struct OwnedChannel {
		node_index: u32,
		path: AnimationPath,
		interpolation: AnimationInterpolation,
		timestamps: Vec<f32>,
		values: Vec<f32>,
	}

	for anim in document.animations() {
		let mut duration: f32 = 0.0;
		let mut chan_storage: Vec<OwnedChannel> = Vec::new();

		for ch in anim.channels() {
			let reader = ch.reader(|b| Some(&buffers[b.index()]));
			let Some(inputs) = reader.read_inputs() else { continue };
			let timestamps: Vec<f32> = inputs.collect();
			if let Some(&last) = timestamps.last() {
				duration = duration.max(last);
			}

			let Some(outputs) = reader.read_outputs() else { continue };
			let (path, values): (AnimationPath, Vec<f32>) = match outputs {
				gltf::animation::util::ReadOutputs::Translations(it) => (
					AnimationPath::Translation,
					it.flat_map(|v| turn(v.map(|c| c * raw.scale))).collect(),
				),
				gltf::animation::util::ReadOutputs::Rotations(it) => (AnimationPath::Rotation, it.into_f32().flat_map(turn_quat).collect()),
				gltf::animation::util::ReadOutputs::Scales(it) => (AnimationPath::Scale, it.flatten().collect()),
				gltf::animation::util::ReadOutputs::MorphTargetWeights(_) => continue,
			};

			let interpolation = match ch.sampler().interpolation() {
				gltf::animation::Interpolation::Linear => AnimationInterpolation::Linear,
				gltf::animation::Interpolation::Step => AnimationInterpolation::Step,
				gltf::animation::Interpolation::CubicSpline => AnimationInterpolation::CubicSpline,
			};

			chan_storage.push(OwnedChannel {
				node_index: ch.target().node().index() as u32,
				path,
				interpolation,
				timestamps,
				values,
			});
		}

		let chan_inputs: Vec<AnimationChannelInput<'_>> = chan_storage
			.iter()
			.map(|c| AnimationChannelInput {
				node_index: c.node_index,
				path: c.path,
				interpolation: c.interpolation,
				timestamps: &c.timestamps,
				values: &c.values,
			})
			.collect();

		writer.add_animation(
			anim.name().map(str::to_string).unwrap_or_else(|| format!("anim_{}", anim.index())),
			duration,
			&chan_inputs,
		);
	}

	Ok(())
}
