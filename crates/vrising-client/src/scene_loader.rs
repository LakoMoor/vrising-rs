//! Clean 1:1 UnityFS + DOTSBIN `.entities` + `TileBlob` scene loader for `vrising-client`.
//! Reads original V Rising assets directly into `rrising-render` GPU buffers and
//! `vrising-sim::map_collision::TileCollisionMap`.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use rrising_content::catalog::RuntimeContentCatalog;
use rrising_content::entity_scenes::SceneFile;
use rrising_content::tile_catalog::TileTemplateCatalog;
use rrising_content::type_layouts::{TypeLayouts, LOCAL_TO_WORLD_HASH};
use rrising_content::GameContent;
use rrising_ecs::MaterialMeshInfo;
use rrising_render::{mesh, DrawCall, GpuMesh, GpuTexture, Instance, Renderer, Vertex};
use unity_formats::player::{ObjRef, PPtr};
use unity_formats::texture::{TextureFormat, UnityTexture};
use vrising_sim::map_collision::{TileCollisionMap, TILE_SIZE};

const MATERIAL_MESH_INFO_HASH: u64 = 0x3ae3_a524_8a68_9306;
const MANAGED_RENDER_MESH_ARRAY_HASH: u64 = 0xf423_fa42_b77d_7330;

pub struct DrawBatch {
    pub mesh_idx: usize,
    pub tex_idx: Option<usize>,
    pub cutout: bool,
    pub instances: Vec<Instance>,
}

pub struct LoadedWorld {
    pub content: GameContent,
    pub meshes: Vec<GpuMesh>,
    pub textures: Vec<GpuTexture>,
    pub batches: Vec<DrawBatch>,
    #[allow(dead_code)]
    pub collision: TileCollisionMap,
    #[allow(dead_code)]
    pub bounds_min: [f32; 3],
    #[allow(dead_code)]
    pub bounds_max: [f32; 3],
    pub resolved_instances: usize,
    pub blocked_tiles: usize,
}

impl LoadedWorld {
    pub fn draw_calls<'a>(&'a self, neutral: &'a wgpu::TextureView) -> Vec<DrawCall<'a>> {
        self.batches
            .iter()
            .filter(|b| !b.instances.is_empty())
            .map(|b| DrawCall {
                mesh: &self.meshes[b.mesh_idx],
                instances: &b.instances,
                texture: b.tex_idx.map(|i| &self.textures[i].view).unwrap_or(neutral),
                cutout: b.cutout,
            })
            .collect()
    }

    #[allow(dead_code)]
    pub fn center(&self) -> [f32; 3] {
        [
            0.5 * (self.bounds_min[0] + self.bounds_max[0]),
            0.5 * (self.bounds_min[1] + self.bounds_max[1]),
            0.5 * (self.bounds_min[2] + self.bounds_max[2]),
        ]
    }
}

fn guid_windows_to_file_name(value: [u32; 4]) -> String {
    value
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .map(|b| format!("{:02x}", b.rotate_left(4)))
        .collect()
}

fn find_referenced_objects(
    content: &GameContent,
    catalog: &RuntimeContentCatalog,
    scene_path: &Path,
) -> Result<ObjRef> {
    let name = scene_path
        .file_name()
        .and_then(|n| n.to_str())
        .context("scene filename")?;
    let stem = name.split('.').next().context("scene stem")?;
    let header_path = scene_path.with_file_name(format!("{stem}.entityheader"));
    let header = std::fs::read(&header_path)
        .with_context(|| format!("reading {}", header_path.display()))?;

    let mut by_guid: HashMap<[u8; 16], Vec<usize>> = HashMap::new();
    for (i, o) in catalog.objects.iter().enumerate() {
        let mut g = [0u8; 16];
        g.copy_from_slice(&o.object_id[16..32]);
        if g != [0; 16] {
            by_guid.entry(g).or_default().push(i);
        }
    }
    for w in header.windows(16) {
        let Some(hits) = w.try_into().ok().and_then(|k: [u8; 16]| by_guid.get(&k)) else {
            continue;
        };
        for &i in hits {
            let o = &catalog.objects[i];
            let file = guid_windows_to_file_name(catalog.files[o.file_index].id.value);
            let r = ObjRef {
                file,
                path_id: o.local_identifier,
            };
            if content.player().class_id(&r).is_some()
                && content.player().script_class(&r).ok().flatten().as_deref()
                    == Some("Unity.Scenes.ReferencedUnityObjects")
            {
                return Ok(r);
            }
        }
    }
    bail!(
        "no ReferencedUnityObjects found for {}",
        scene_path.display()
    )
}

fn parse_pptr_table(bytes: &[u8]) -> Result<Vec<PPtr>> {
    ensure!(bytes.len() >= 4, "empty ReferencedUnityObjects");
    let n = u32::from_le_bytes(bytes[0..4].try_into()?) as usize;
    ensure!(4 + n * 12 <= bytes.len(), "PPtr table overruns asset");
    Ok((0..n)
        .map(|i| {
            let b = &bytes[4 + i * 12..16 + i * 12];
            PPtr {
                file_id: i32::from_le_bytes(b[0..4].try_into().unwrap()),
                path_id: i64::from_le_bytes(b[4..12].try_into().unwrap()),
            }
        })
        .collect())
}

fn parse_index_arrays(blob: &[u8], limit: usize) -> Result<(Vec<i32>, Vec<i32>, usize)> {
    fn read(blob: &[u8], at: &mut usize, limit: usize) -> Result<Vec<i32>> {
        let n = i32::from_le_bytes(blob.get(*at..*at + 4).context("short")?.try_into()?);
        ensure!(n >= 0, "negative len");
        let n = n as usize;
        *at += 4;
        let raw = blob.get(*at..*at + n * 4).context("overrun")?;
        *at += n * 4;
        let v: Vec<i32> = raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| i32::from_le_bytes(*c))
            .collect();
        ensure!(v
            .iter()
            .all(|&x| x == -1 || (x >= 0 && (x as usize) < limit)));
        Ok(v)
    }
    let mut at = 2;
    let a = read(blob, &mut at, limit)?;
    at += 1;
    let b = read(blob, &mut at, limit)?;
    Ok((a, b, at))
}

fn read_base_map(content: &GameContent, r: &ObjRef) -> Result<UnityTexture> {
    if content.player().class_name(r) != Some("Texture2DArray") {
        return content.read_texture(r);
    }
    let t = content
        .player()
        .decode(r)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let int = |k: &str| {
        t.get(k)
            .and_then(|v| v.as_i64())
            .with_context(|| format!("missing {k}"))
    };
    let (w, h) = (int("m_Width")? as u32, int("m_Height")? as u32);
    let (depth, mips) = (int("m_Depth")? as usize, int("m_MipCount")? as u32);
    let graphics = int("m_Format")?;
    let (format, srgb) = match graphics {
        96 | 97 => (10, graphics == 96),
        100 | 101 => (12, graphics == 100),
        102 => (26, false),
        104 => (27, false),
        108 | 109 => (25, graphics == 108),
        other => bail!("unmapped Texture2DArray GraphicsFormat {other}"),
    };
    let stream = t
        .get("m_StreamData")
        .map(unity_formats::resource::StreamingInfo::of)
        .transpose()
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .flatten();
    let data = match stream {
        Some(s) => content
            .player()
            .read_stream(&r.file, &s)
            .map_err(|e| anyhow::anyhow!("{e}"))?,
        None => t
            .get("image data")
            .and_then(|v| v.as_bytes())
            .context("no image data")?
            .to_vec(),
    };
    let tf = TextureFormat::from_id(format).map_err(|e| anyhow::anyhow!("{e}"))?;
    let slice: usize = (0..mips)
        .map(|i| {
            tf.level_size((w >> i).max(1), (h >> i).max(1))
                .context("level size")
        })
        .sum::<Result<usize>>()?;
    ensure!(slice.checked_mul(depth) == Some(data.len()));
    Ok(UnityTexture {
        name: t
            .get("m_Name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned(),
        width: w,
        height: h,
        format,
        mips,
        srgb,
        usage: 0,
        wrap: [0, 0],
        filter: 1,
        mip_bias: 0.0,
        aniso: 1,
        data: data[..slice].to_vec(),
        unity: content
            .player()
            .file(&r.file)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .unity,
    })
}

fn base_map_ref(mat: &unity_formats::material::UnityMaterialData) -> Option<ObjRef> {
    const SLOTS: &[&str] = &[
        "_BaseColorMap",
        "_BaseMap",
        "_MainTex",
        "_AlbedoMap",
        "_DiffuseMap",
        "_Albedo",
        "_ColorMap",
    ];
    for slot in SLOTS {
        if let Some((_, env)) = mat.textures.iter().find(|(k, _)| k == slot) {
            if let Some(t) = &env.texture {
                return Some(t.clone());
            }
        }
    }
    mat.textures.iter().find_map(|(_, env)| env.texture.clone())
}

fn is_cutout(m: &unity_formats::material::UnityMaterialData) -> bool {
    m.keywords.iter().any(|k| k == "_ALPHATEST_ON")
        || m.floats
            .iter()
            .any(|(k, v)| (k == "_AlphaCutoffEnable" || k == "_AlphaClip") && *v == 1.0)
        || (2450..3000).contains(&m.render_queue)
}

fn is_transparent(m: &unity_formats::material::UnityMaterialData) -> bool {
    m.keywords.iter().any(|k| k == "_SURFACE_TYPE_TRANSPARENT")
        || m.floats
            .iter()
            .any(|(k, v)| k == "_SurfaceType" && *v == 1.0)
        || m.render_queue >= 3000
}

fn unit_tile_quad() -> (Vec<Vertex>, Vec<u32>) {
    let h = TILE_SIZE * 0.45;
    let y = 0.08;
    let verts = vec![
        Vertex {
            position: [-h, y, -h],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 0.0],
        },
        Vertex {
            position: [h, y, -h],
            normal: [0.0, 1.0, 0.0],
            uv: [1.0, 0.0],
        },
        Vertex {
            position: [h, y, h],
            normal: [0.0, 1.0, 0.0],
            uv: [1.0, 1.0],
        },
        Vertex {
            position: [-h, y, h],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 1.0],
        },
    ];
    (verts, vec![0, 1, 2, 0, 2, 3])
}

pub fn load_world_chunk(
    renderer: &Renderer,
    data_dir: &Path,
    tpk_path: &Path,
    layouts_path: &Path,
    scene_path: &Path,
    show_collision_overlay: bool,
) -> Result<LoadedWorld> {
    let archives_dir = data_dir.join("StreamingAssets/ContentArchives");
    let catalog = RuntimeContentCatalog::open(&archives_dir.join("archive_dependencies.bin"))?;
    let archives = catalog.archive_paths(&archives_dir);
    let content = GameContent::open(data_dir, &archives, tpk_path)?;
    let layouts = TypeLayouts::from_json(&std::fs::read(layouts_path)?)?;
    let scene = SceneFile::open(scene_path)?;
    let resolved = layouts.resolve_scene(&scene)?;
    let sc = scene.shared_and_managed_components()?;
    let ruo = find_referenced_objects(&content, &catalog, scene_path)?;
    let (_, bytes) = content
        .player()
        .behaviour(&ruo)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let pptrs = parse_pptr_table(&bytes)?;
    let resolve = |i: i32| -> Option<ObjRef> {
        content
            .player()
            .resolve_pptr(&ruo.file, *pptrs.get(usize::try_from(i).ok()?)?)
            .ok()
            .flatten()
    };
    let class_of = |v: &[i32]| {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for &i in v {
            if let Some(r) = resolve(i) {
                if let Some(c) = content.player().class_name(&r) {
                    *counts.entry(c).or_default() += 1;
                }
            }
        }
        counts
            .into_iter()
            .max_by_key(|(_, n)| *n)
            .map(|(c, _)| c.to_owned())
    };

    struct ArrayTable {
        meshes: Vec<Option<ObjRef>>,
        materials: Vec<Option<ObjRef>>,
    }
    let mut tables: HashMap<i32, ArrayTable> = HashMap::new();
    let mut cursor = 0usize;
    for (j, rec) in sc.managed_shared_records.iter().enumerate() {
        if rec.stable_type_hash != MANAGED_RENDER_MESH_ARRAY_HASH {
            continue;
        }
        for off in cursor..sc.managed_blob.len() {
            let Ok((a, b, end)) = parse_index_arrays(&sc.managed_blob[off..], pptrs.len()) else {
                continue;
            };
            if a.is_empty() || b.is_empty() {
                continue;
            }
            let (m_idx, mat_idx) = match (class_of(&a).as_deref(), class_of(&b).as_deref()) {
                (Some("Mesh"), Some("Material")) => (a, b),
                (Some("Material"), Some("Mesh")) => (b, a),
                _ => continue,
            };
            let serialized = i32::try_from(sc.unmanaged.len() + j + 1)?;
            tables.insert(
                serialized,
                ArrayTable {
                    meshes: m_idx.into_iter().map(resolve).collect(),
                    materials: mat_idx.into_iter().map(resolve).collect(),
                },
            );
            cursor = off + end;
            break;
        }
    }

    let mut meshes = Vec::new();
    let mut textures = Vec::new();
    let mut mesh_cache: HashMap<ObjRef, Option<usize>> = HashMap::new();
    let mut mat_cache: HashMap<ObjRef, (Option<usize>, bool, bool)> = HashMap::new();
    let mut tex_cache: HashMap<ObjRef, Option<usize>> = HashMap::new();
    let mut batch_map: HashMap<(usize, Option<usize>, bool), usize> = HashMap::new();
    let mut batches: Vec<DrawBatch> = Vec::new();

    let mut bounds_min = [f32::INFINITY; 3];
    let mut bounds_max = [f32::NEG_INFINITY; 3];
    let mut resolved_instances = 0usize;

    // Map each chunk to its shared component remap slice.
    let mut chunk_values: Vec<&[i32]> = Vec::with_capacity(resolved.chunks.len());
    let mut at = 0usize;
    let mut mapping_ok = true;
    for chunk in &resolved.chunks {
        let k = match resolved
            .archetypes
            .get(chunk.header.archetype_index as usize)
        {
            Some(Some(a)) => a
                .types
                .iter()
                .filter(|t| t.is_shared_component_type() && !t.is_chunk_component())
                .count(),
            _ => {
                mapping_ok = false;
                0
            }
        };
        let slice = sc
            .shared_component_remap
            .get(at..at + k)
            .unwrap_or_else(|| {
                mapping_ok = false;
                &[]
            });
        chunk_values.push(slice);
        at += k;
    }
    if mapping_ok {
        mapping_ok = at == sc.shared_component_remap.len();
    }

    for (ci, chunk) in resolved.chunks.iter().enumerate() {
        let table = if mapping_ok {
            chunk_values
                .get(ci)
                .and_then(|vals| vals.iter().find_map(|id| tables.get(id)))
        } else if tables.len() == 1 {
            tables.values().next()
        } else {
            None
        };
        let Some(table) = table else {
            continue;
        };

        for row in 0..chunk.header.count as usize {
            let Some(m) = resolved.component_f32s::<16>(ci, row, LOCAL_TO_WORLD_HASH)? else {
                continue;
            };
            if m.iter().any(|x| !x.is_finite()) {
                continue;
            }
            let Some(mmi_bytes) = resolved.component_bytes(ci, row, MATERIAL_MESH_INFO_HASH)?
            else {
                continue;
            };
            if mmi_bytes.len() < 8 {
                continue;
            }
            let info = MaterialMeshInfo {
                material: i32::from_le_bytes(mmi_bytes[0..4].try_into().unwrap()),
                mesh: i32::from_le_bytes(mmi_bytes[4..8].try_into().unwrap()),
                sub_mesh_index_info: 0,
            };
            if info.has_material_mesh_index_range()
                || info.is_runtime_mesh()
                || info.is_runtime_material()
            {
                continue;
            }
            let Some(Some(mesh_ref)) = usize::try_from(info.mesh_array_index())
                .ok()
                .and_then(|i| table.meshes.get(i))
            else {
                continue;
            };
            let mesh_idx = *mesh_cache.entry(mesh_ref.clone()).or_insert_with(|| {
                let um = content.read_mesh(mesh_ref).ok()?;
                let gpu = renderer.upload_mesh(&um).ok()?;
                meshes.push(gpu);
                Some(meshes.len() - 1)
            });
            let Some(mesh_idx) = mesh_idx else { continue };

            let (tex_idx, cutout, transparent) = match usize::try_from(info.material_array_index())
                .ok()
                .and_then(|i| table.materials.get(i))
                .and_then(|o| o.as_ref())
            {
                None => (None, false, false),
                Some(mat_ref) => *mat_cache.entry(mat_ref.clone()).or_insert_with(|| {
                    let Ok(mat) = content.read_material(mat_ref) else {
                        return (None, false, false);
                    };
                    let tr = is_transparent(&mat);
                    let co = is_cutout(&mat);
                    let tx = base_map_ref(&mat).and_then(|tr_ref| {
                        *tex_cache.entry(tr_ref.clone()).or_insert_with(|| {
                            let ut = read_base_map(&content, &tr_ref).ok()?;
                            let gpu = renderer.upload_texture(&ut).ok()?;
                            textures.push(gpu);
                            Some(textures.len() - 1)
                        })
                    });
                    (tx, co, tr)
                }),
            };
            if transparent {
                continue;
            }

            let tx = m[12];
            let ty = m[13];
            let tz = m[14];
            bounds_min[0] = bounds_min[0].min(tx);
            bounds_min[1] = bounds_min[1].min(ty);
            bounds_min[2] = bounds_min[2].min(tz);
            bounds_max[0] = bounds_max[0].max(tx);
            bounds_max[1] = bounds_max[1].max(ty);
            bounds_max[2] = bounds_max[2].max(tz);

            let key = (mesh_idx, tex_idx, cutout);
            let bi = *batch_map.entry(key).or_insert_with(|| {
                batches.push(DrawBatch {
                    mesh_idx,
                    tex_idx,
                    cutout,
                    instances: Vec::new(),
                });
                batches.len() - 1
            });
            batches[bi].instances.push(Instance {
                model: [
                    [m[0], m[1], m[2], m[3]],
                    [m[4], m[5], m[6], m[7]],
                    [m[8], m[9], m[10], m[11]],
                    [m[12], m[13], m[14], m[15]],
                ],
            });
            resolved_instances += 1;
        }
    }

    // Load 1:1 tile collision & heights into `vrising_sim::map_collision::TileCollisionMap`
    // from both the client scene AND matching server scene (where dense TileBlobs live).
    let mut collision = TileCollisionMap::new();
    let mut blocked_tiles = 0usize;
    let mut height_tiles = 0usize;
    let mut tile_cat = TileTemplateCatalog::default();
    let mut ingest_tiles = |sf: &SceneFile, ly: &TypeLayouts| -> usize {
        if let Ok((flags, heights)) = tile_cat.collect_scene_collision_and_heights(sf, ly) {
            for (tile, bits) in flags {
                collision.insert_flags(tile, bits);
                if bits != 0 {
                    blocked_tiles += 1;
                }
            }
            for (tile, h) in heights {
                collision.insert_height(tile, h);
                height_tiles += 1;
            }
        }
        blocked_tiles
    };
    let mut cur_blocked = ingest_tiles(&scene, &layouts);
    // Also ingest server-side TileBlobs for the same scene GUID (and nearby server tile scenes
    // when the primary visual chunk does not embed dense server TileBlobs).
    let server_scenes = Path::new(
        r"e:\Games\steamapps\common\VRising\VRising_Server\VRisingServer_Data\StreamingAssets\EntityScenes",
    );
    let server_layouts_path = std::env::temp_dir().join("rrising-server-type-layouts.json");
    let srv_layouts_opt = std::fs::read(&server_layouts_path)
        .ok()
        .and_then(|b| TypeLayouts::from_server_json(&b).ok());
    let tile_layouts = srv_layouts_opt.as_ref().unwrap_or(&layouts);
    if let Some(fname) = scene_path.file_name() {
        let srv_scene_path = server_scenes.join(fname);
        if let Ok(srv_sf) = SceneFile::open(&srv_scene_path) {
            cur_blocked = ingest_tiles(&srv_sf, tile_layouts);
        }
    }
    if cur_blocked == 0 {
        if let Ok(entries) = std::fs::read_dir(server_scenes) {
            let mut scanned = 0usize;
            for ent in entries.flatten() {
                let p = ent.path();
                if p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(".0.entities"))
                {
                    if let Ok(srv_sf) = SceneFile::open(&p) {
                        cur_blocked = ingest_tiles(&srv_sf, tile_layouts);
                        scanned += 1;
                    }
                    if cur_blocked >= 2_000 || scanned >= 40 {
                        break;
                    }
                }
            }
        }
    }
    drop(ingest_tiles);
    log::info!("ingested {blocked_tiles} blocked tiles and {height_tiles} height samples");

    // Optional visual overlay of 1:1 Ghidra `TileCollisionMap` blocked tiles.
    if show_collision_overlay && blocked_tiles > 0 {
        let (q_verts, q_inds) = unit_tile_quad();
        let quad_mesh = mesh::upload_vertices(
            renderer.device(),
            "collision_tile_quad",
            &q_verts,
            &q_inds,
            1,
            false,
        )?;
        let quad_idx = meshes.len();
        meshes.push(quad_mesh);
        let red_tex =
            rrising_render::texture::TextureData::flat("collision_red", [220, 48, 48, 255])
                .upload(
                    renderer.device(),
                    renderer.queue(),
                    renderer.device().features(),
                )?;
        let red_idx = textures.len();
        textures.push(red_tex);

        let cx = 0.5 * (bounds_min[0] + bounds_max[0]);
        let cz = 0.5 * (bounds_min[2] + bounds_max[2]);
        let mut tile_instances = Vec::new();
        let c_tx = (cx / TILE_SIZE).floor() as i32;
        let c_tz = (cz / TILE_SIZE).floor() as i32;
        for tx in (c_tx - 48)..=(c_tx + 48) {
            for tz in (c_tz - 48)..=(c_tz + 48) {
                if collision.flags_at([tx, tz]) != 0 {
                    let wx = (tx as f32 + 0.5) * TILE_SIZE;
                    let wz = (tz as f32 + 0.5) * TILE_SIZE;
                    let wy = collision.height_at_xz([wx, wz]).unwrap_or(bounds_min[1]);
                    tile_instances.push(Instance {
                        model: [
                            [1.0, 0.0, 0.0, 0.0],
                            [0.0, 1.0, 0.0, 0.0],
                            [0.0, 0.0, 1.0, 0.0],
                            [wx, wy, wz, 1.0],
                        ],
                    });
                }
            }
        }
        if !tile_instances.is_empty() {
            batches.push(DrawBatch {
                mesh_idx: quad_idx,
                tex_idx: Some(red_idx),
                cutout: false,
                instances: tile_instances,
            });
        }
    }

    if !bounds_min[0].is_finite() {
        bounds_min = [0.0; 3];
        bounds_max = [1.0; 3];
    }

    Ok(LoadedWorld {
        content,
        meshes,
        textures,
        batches,
        collision,
        bounds_min,
        bounds_max,
        resolved_instances,
        blocked_tiles,
    })
}
