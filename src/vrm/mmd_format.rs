//! Reading MikuMikuDance models: PMX 2.0 and 2.1, and the older PMD. Both are read into the same
//! plain description, in MMD's own units and left-handed coordinates; [`super::mmd`] turns it
//! into a [`super::Model`].
//!
//! Written from the publicly documented file layouts. PMD and VMD text is Shift-JIS, PMX text is
//! UTF-16 or UTF-8.

use crate::language::tr;
use glam::{Vec2, Vec3, Vec4};

/// Text in PMD and VMD files.
pub fn shift_jis(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
    let (text, _, _) = encoding_rs::SHIFT_JIS.decode(&bytes[..end]);
    text.trim().to_owned()
}

/// Reads little-endian values, failing cleanly at the end of the data.
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }

    pub fn bytes(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(count).filter(|&end| end <= self.bytes.len());
        let end = end.ok_or_else(|| tr!("the file ends too soon").to_owned())?;
        let bytes = &self.bytes[self.at..end];
        self.at = end;
        Ok(bytes)
    }

    pub fn u8(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }

    pub fn i8(&mut self) -> Result<i8, String> {
        Ok(self.u8()? as i8)
    }

    pub fn u16(&mut self) -> Result<u16, String> {
        let bytes = self.bytes(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    pub fn i16(&mut self) -> Result<i16, String> {
        Ok(self.u16()? as i16)
    }

    pub fn u32(&mut self) -> Result<u32, String> {
        let bytes = self.bytes(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }

    pub fn f32(&mut self) -> Result<f32, String> {
        let value = f32::from_bits(self.u32()?);
        Ok(if value.is_finite() { value } else { 0.0 })
    }

    pub fn vec2(&mut self) -> Result<Vec2, String> {
        Ok(Vec2::new(self.f32()?, self.f32()?))
    }

    pub fn vec3(&mut self) -> Result<Vec3, String> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }

    pub fn vec4(&mut self) -> Result<Vec4, String> {
        Ok(Vec4::new(self.f32()?, self.f32()?, self.f32()?, self.f32()?))
    }

    /// A count of items, each at least `item_size` bytes, that must fit in what is left.
    pub fn count(&self, count: usize, item_size: usize) -> Result<usize, String> {
        if count.saturating_mul(item_size.max(1)) > self.remaining() {
            return Err(tr!("a count in the file is larger than the file").to_owned());
        }
        Ok(count)
    }

    pub fn shift_jis(&mut self, length: usize) -> Result<String, String> {
        Ok(shift_jis(self.bytes(length)?))
    }

    pub fn skip(&mut self, count: usize) -> Result<(), String> {
        self.bytes(count).map(|_| ())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
    /// Bone indices, with weights; unused slots have weight 0.
    pub bones: [usize; 4],
    pub weights: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SphereMode {
    None,
    Multiply,
    Add,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toon {
    None,
    /// One of MMD's own toon01.bmp to toon10.bmp, 0 to 9.
    Shared(u8),
    /// A texture of the model.
    Texture(usize),
}

#[derive(Debug, Clone)]
pub struct Material {
    pub diffuse: Vec4,
    pub ambient: Vec3,
    pub double_sided: bool,
    pub edge: bool,
    pub edge_color: Vec4,
    pub edge_size: f32,
    pub texture: Option<usize>,
    pub sphere: Option<usize>,
    pub sphere_mode: SphereMode,
    pub toon: Toon,
    /// Number of indices (three per triangle), following the previous material's.
    pub index_count: usize,
}

#[derive(Debug, Clone)]
pub struct Bone {
    pub name: String,
    pub english: String,
    pub position: Vec3,
    pub parent: Option<usize>,
}

#[derive(Debug, Clone)]
pub enum MorphKind {
    /// Vertex offsets.
    Vertex(Vec<(usize, Vec3)>),
    /// Other morphs, each with a share.
    Group(Vec<(usize, f32)>),
    /// Morphs of bones, UVs or materials, which are not used.
    Other,
}

#[derive(Debug, Clone)]
pub struct Morph {
    pub name: String,
    pub english: String,
    pub kind: MorphKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Sphere,
    Box,
    Capsule,
}

/// A body of MMD's physics, which moves its bone when it is dynamic.
#[derive(Debug, Clone)]
pub struct RigidBody {
    pub bone: Option<usize>,
    pub group: u8,
    /// Groups this body does not collide with, one bit each.
    pub no_collision: u16,
    pub shape: Shape,
    pub size: Vec3,
    /// In model space.
    pub position: Vec3,
    /// Euler angles in radians.
    pub rotation: Vec3,
    pub angular_damping: f32,
    /// Whether physics moves the bone (rather than the bone moving the body).
    pub dynamic: bool,
}

/// A model as the file describes it, in MMD units and coordinates.
#[derive(Debug, Clone, Default)]
pub struct MmdModel {
    pub name: String,
    pub english_name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Texture file paths, relative to the model's folder.
    pub textures: Vec<String>,
    pub materials: Vec<Material>,
    pub bones: Vec<Bone>,
    pub morphs: Vec<Morph>,
    pub bodies: Vec<RigidBody>,
}

/// Reads a PMX or PMD file.
pub fn parse(bytes: &[u8]) -> Result<MmdModel, String> {
    if bytes.starts_with(b"PMX ") {
        parse_pmx(bytes)
    } else if bytes.starts_with(b"Pmd") {
        parse_pmd(bytes)
    } else {
        Err(tr!("This is not a PMX or PMD model").to_owned())
    }
}

/// The sizes of indices in a PMX file and how its text is encoded.
struct PmxGlobals {
    utf8: bool,
    extra_uvs: usize,
    vertex_index: usize,
    texture_index: usize,
    material_index: usize,
    bone_index: usize,
    morph_index: usize,
    body_index: usize,
}

impl PmxGlobals {
    fn text(&self, reader: &mut Reader) -> Result<String, String> {
        let length = reader.i32()?;
        let length = usize::try_from(length).map_err(|_| tr!("a text has a negative length").to_owned())?;
        let bytes = reader.bytes(length)?;
        Ok(if self.utf8 {
            String::from_utf8_lossy(bytes).into_owned()
        } else {
            let units: Vec<u16> = bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
            String::from_utf16_lossy(&units)
        })
    }

    /// A vertex index: unsigned for sizes 1 and 2, signed for 4.
    fn vertex(&self, reader: &mut Reader) -> Result<usize, String> {
        Ok(match self.vertex_index {
            1 => usize::from(reader.u8()?),
            2 => usize::from(reader.u16()?),
            _ => usize::try_from(reader.i32()?).map_err(|_| tr!("a vertex index is negative").to_owned())?,
        })
    }

    /// Another kind of index: signed, with -1 for none.
    fn index(size: usize, reader: &mut Reader) -> Result<Option<usize>, String> {
        let value = match size {
            1 => i32::from(reader.i8()?),
            2 => i32::from(reader.i16()?),
            _ => reader.i32()?,
        };
        Ok(usize::try_from(value).ok())
    }

    fn texture(&self, reader: &mut Reader) -> Result<Option<usize>, String> {
        Self::index(self.texture_index, reader)
    }

    fn material(&self, reader: &mut Reader) -> Result<Option<usize>, String> {
        Self::index(self.material_index, reader)
    }

    fn bone(&self, reader: &mut Reader) -> Result<Option<usize>, String> {
        Self::index(self.bone_index, reader)
    }

    fn morph(&self, reader: &mut Reader) -> Result<Option<usize>, String> {
        Self::index(self.morph_index, reader)
    }

    fn body(&self, reader: &mut Reader) -> Result<Option<usize>, String> {
        Self::index(self.body_index, reader)
    }
}

fn parse_pmx(bytes: &[u8]) -> Result<MmdModel, String> {
    let mut reader = Reader::new(bytes);
    reader.skip(4)?;
    let version = reader.f32()?;
    if !(1.9..2.2).contains(&version) {
        return Err(tr!("PMX version {version} is not supported", version));
    }
    let global_count = usize::from(reader.u8()?);
    let globals = reader.bytes(global_count)?;
    if globals.len() < 8 {
        return Err(tr!("the PMX header is incomplete").to_owned());
    }
    let size = |value: u8| match value {
        1 | 2 | 4 => Ok(usize::from(value)),
        _ => Err(tr!("the PMX header has an unknown index size").to_owned()),
    };
    let g = PmxGlobals {
        utf8: globals[0] == 1,
        extra_uvs: usize::from(globals[1].min(4)),
        vertex_index: size(globals[2])?,
        texture_index: size(globals[3])?,
        material_index: size(globals[4])?,
        bone_index: size(globals[5])?,
        morph_index: size(globals[6])?,
        body_index: size(globals[7])?,
    };

    let mut model = MmdModel {
        name: g.text(&mut reader)?,
        english_name: g.text(&mut reader)?,
        ..MmdModel::default()
    };
    let _comment = g.text(&mut reader)?;
    let _english_comment = g.text(&mut reader)?;

    let vertex_count = usize::try_from(reader.i32()?).unwrap_or(0);
    let vertex_count = reader.count(vertex_count, 33)?;
    model.vertices.reserve(vertex_count);
    for _ in 0..vertex_count {
        let position = reader.vec3()?;
        let normal = reader.vec3()?;
        let uv = reader.vec2()?;
        reader.skip(16 * g.extra_uvs)?;
        let mut bones = [0usize; 4];
        let mut weights = [0.0f32; 4];
        match reader.u8()? {
            // BDEF1
            0 => {
                bones[0] = g.bone(&mut reader)?.unwrap_or(0);
                weights[0] = 1.0;
            }
            // BDEF2, and SDEF, which blends the same two bones linearly here.
            kind @ (1 | 3) => {
                bones[0] = g.bone(&mut reader)?.unwrap_or(0);
                bones[1] = g.bone(&mut reader)?.unwrap_or(0);
                weights[0] = reader.f32()?.clamp(0.0, 1.0);
                weights[1] = 1.0 - weights[0];
                if kind == 3 {
                    reader.skip(36)?;
                }
            }
            // BDEF4 and QDEF
            2 | 4 => {
                for bone in &mut bones {
                    *bone = g.bone(&mut reader)?.unwrap_or(0);
                }
                for weight in &mut weights {
                    *weight = reader.f32()?.max(0.0);
                }
                let total: f32 = weights.iter().sum();
                if total > 0.0 {
                    for weight in &mut weights {
                        *weight /= total;
                    }
                } else {
                    weights = [1.0, 0.0, 0.0, 0.0];
                }
            }
            other => return Err(tr!("unknown vertex weight type {kind}", kind = other)),
        }
        let _edge_scale = reader.f32()?;
        model.vertices.push(Vertex { position, normal, uv, bones, weights });
    }

    let index_count = usize::try_from(reader.i32()?).unwrap_or(0);
    let index_count = reader.count(index_count, g.vertex_index)?;
    model.indices.reserve(index_count);
    for _ in 0..index_count {
        let index = g.vertex(&mut reader)?;
        model.indices.push(u32::try_from(index).map_err(|_| tr!("a vertex index is too large").to_owned())?);
    }

    let texture_count = usize::try_from(reader.i32()?).unwrap_or(0);
    for _ in 0..reader.count(texture_count, 4)? {
        model.textures.push(g.text(&mut reader)?);
    }

    let material_count = usize::try_from(reader.i32()?).unwrap_or(0);
    for _ in 0..reader.count(material_count, 50)? {
        let _name = g.text(&mut reader)?;
        let _english = g.text(&mut reader)?;
        let diffuse = reader.vec4()?;
        let _specular = reader.vec3()?;
        let _shininess = reader.f32()?;
        let ambient = reader.vec3()?;
        let flags = reader.u8()?;
        let edge_color = reader.vec4()?;
        let edge_size = reader.f32()?;
        let texture = g.texture(&mut reader)?;
        let sphere = g.texture(&mut reader)?;
        let sphere_mode = match reader.u8()? {
            1 => SphereMode::Multiply,
            2 => SphereMode::Add,
            _ => SphereMode::None,
        };
        let toon = if reader.u8()? == 1 {
            Toon::Shared(reader.u8()?.min(9))
        } else {
            g.texture(&mut reader)?.map_or(Toon::None, Toon::Texture)
        };
        let _memo = g.text(&mut reader)?;
        let index_count = usize::try_from(reader.i32()?).unwrap_or(0);
        model.materials.push(Material {
            diffuse,
            ambient,
            double_sided: flags & 0x01 != 0,
            edge: flags & 0x10 != 0,
            edge_color,
            edge_size,
            texture,
            sphere: sphere.filter(|_| sphere_mode != SphereMode::None),
            sphere_mode,
            toon,
            index_count,
        });
    }

    let bone_count = usize::try_from(reader.i32()?).unwrap_or(0);
    for _ in 0..reader.count(bone_count, 20)? {
        let name = g.text(&mut reader)?;
        let english = g.text(&mut reader)?;
        let position = reader.vec3()?;
        let parent = g.bone(&mut reader)?;
        let _layer = reader.i32()?;
        let flags = reader.u16()?;
        if flags & 0x0001 != 0 {
            g.bone(&mut reader)?;
        } else {
            reader.vec3()?;
        }
        // Bones that take on part of another's rotation or movement (付与). The dancer poses the
        // bones that carry the skin directly, so this is not needed.
        if flags & 0x0300 != 0 {
            g.bone(&mut reader)?;
            reader.f32()?;
        }
        if flags & 0x0400 != 0 {
            reader.vec3()?;
        }
        if flags & 0x0800 != 0 {
            reader.vec3()?;
            reader.vec3()?;
        }
        if flags & 0x2000 != 0 {
            reader.i32()?;
        }
        if flags & 0x0020 != 0 {
            g.bone(&mut reader)?;
            reader.i32()?;
            reader.f32()?;
            let links = usize::try_from(reader.i32()?).unwrap_or(0);
            for _ in 0..reader.count(links, g.bone_index + 1)? {
                g.bone(&mut reader)?;
                if reader.u8()? == 1 {
                    reader.vec3()?;
                    reader.vec3()?;
                }
            }
        }
        model.bones.push(Bone {
            name,
            english,
            position,
            parent,
        });
    }

    let morph_count = usize::try_from(reader.i32()?).unwrap_or(0);
    for _ in 0..reader.count(morph_count, 14)? {
        let name = g.text(&mut reader)?;
        let english = g.text(&mut reader)?;
        let _panel = reader.u8()?;
        let kind = reader.u8()?;
        let offset_count = usize::try_from(reader.i32()?).unwrap_or(0);
        let offset_count = reader.count(offset_count, 1)?;
        let kind = match kind {
            0 => {
                let mut members = Vec::with_capacity(offset_count);
                for _ in 0..offset_count {
                    let morph = g.morph(&mut reader)?;
                    let share = reader.f32()?;
                    if let Some(morph) = morph {
                        members.push((morph, share));
                    }
                }
                MorphKind::Group(members)
            }
            1 => {
                let mut offsets = Vec::with_capacity(offset_count);
                for _ in 0..offset_count {
                    let vertex = g.vertex(&mut reader)?;
                    offsets.push((vertex, reader.vec3()?));
                }
                MorphKind::Vertex(offsets)
            }
            2 => {
                for _ in 0..offset_count {
                    g.bone(&mut reader)?;
                    reader.skip(28)?;
                }
                MorphKind::Other
            }
            3..=7 => {
                for _ in 0..offset_count {
                    g.vertex(&mut reader)?;
                    reader.skip(16)?;
                }
                MorphKind::Other
            }
            8 => {
                for _ in 0..offset_count {
                    g.material(&mut reader)?;
                    reader.skip(1 + 16 + 12 + 4 + 12 + 16 + 4 + 16 + 16 + 16)?;
                }
                MorphKind::Other
            }
            9 => {
                for _ in 0..offset_count {
                    g.morph(&mut reader)?;
                    reader.skip(4)?;
                }
                MorphKind::Other
            }
            10 => {
                for _ in 0..offset_count {
                    g.body(&mut reader)?;
                    reader.skip(1 + 12 + 12)?;
                }
                MorphKind::Other
            }
            other => return Err(tr!("unknown morph type {kind}", kind = other)),
        };
        model.morphs.push(Morph { name, english, kind });
    }

    // Display frames, then the physics. A model that ends early simply has no physics.
    if read_pmx_display_frames(&g, &mut reader).is_ok() {
        if let Ok(bodies) = read_pmx_bodies(&g, &mut reader) {
            model.bodies = bodies;
        }
    }
    Ok(model)
}

fn read_pmx_display_frames(g: &PmxGlobals, reader: &mut Reader) -> Result<(), String> {
    let frame_count = usize::try_from(reader.i32()?).unwrap_or(0);
    for _ in 0..reader.count(frame_count, 9)? {
        g.text(reader)?;
        g.text(reader)?;
        reader.u8()?;
        let members = usize::try_from(reader.i32()?).unwrap_or(0);
        for _ in 0..reader.count(members, 2)? {
            if reader.u8()? == 0 {
                g.bone(reader)?;
            } else {
                g.morph(reader)?;
            }
        }
    }
    Ok(())
}

fn read_pmx_bodies(g: &PmxGlobals, reader: &mut Reader) -> Result<Vec<RigidBody>, String> {
    let count = usize::try_from(reader.i32()?).unwrap_or(0);
    let mut bodies = Vec::new();
    for _ in 0..reader.count(count, 80)? {
        g.text(reader)?;
        g.text(reader)?;
        let bone = g.bone(reader)?;
        let group = reader.u8()?.min(15);
        let no_collision = reader.u16()?;
        let shape = match reader.u8()? {
            0 => Shape::Sphere,
            1 => Shape::Box,
            _ => Shape::Capsule,
        };
        let size = reader.vec3()?;
        let position = reader.vec3()?;
        let rotation = reader.vec3()?;
        let _mass = reader.f32()?;
        let _linear_damping = reader.f32()?;
        let angular_damping = reader.f32()?;
        let _restitution = reader.f32()?;
        let _friction = reader.f32()?;
        let mode = reader.u8()?;
        bodies.push(RigidBody {
            bone,
            group,
            no_collision,
            shape,
            size,
            position,
            rotation,
            angular_damping,
            dynamic: mode != 0,
        });
    }
    Ok(bodies)
}

fn parse_pmd(bytes: &[u8]) -> Result<MmdModel, String> {
    let mut reader = Reader::new(bytes);
    reader.skip(3)?;
    let _version = reader.f32()?;
    let mut model = MmdModel {
        name: reader.shift_jis(20)?,
        ..MmdModel::default()
    };
    reader.skip(256)?;

    let vertex_count = reader.u32()? as usize;
    let vertex_count = reader.count(vertex_count, 38)?;
    model.vertices.reserve(vertex_count);
    for _ in 0..vertex_count {
        let position = reader.vec3()?;
        let normal = reader.vec3()?;
        let uv = reader.vec2()?;
        let first = usize::from(reader.u16()?);
        let second = usize::from(reader.u16()?);
        let weight = f32::from(reader.u8()?.min(100)) / 100.0;
        let _edge = reader.u8()?;
        model.vertices.push(Vertex {
            position,
            normal,
            uv,
            bones: [first, second, 0, 0],
            weights: [weight, 1.0 - weight, 0.0, 0.0],
        });
    }

    let index_count = reader.u32()? as usize;
    for _ in 0..reader.count(index_count, 2)? {
        model.indices.push(u32::from(reader.u16()?));
    }

    let material_count = reader.u32()? as usize;
    let mut texture_ids = std::collections::HashMap::new();
    let mut texture_index = |name: &str, textures: &mut Vec<String>| -> usize {
        *texture_ids.entry(name.to_lowercase()).or_insert_with(|| {
            textures.push(name.to_owned());
            textures.len() - 1
        })
    };
    let mut toon_of_material = Vec::new();
    for _ in 0..reader.count(material_count, 70)? {
        let diffuse = reader.vec4()?;
        let _shininess = reader.f32()?;
        let _specular = reader.vec3()?;
        let ambient = reader.vec3()?;
        let toon = reader.u8()?;
        let edge = reader.u8()? != 0;
        let index_count = reader.u32()? as usize;
        let files = reader.shift_jis(20)?;
        // "texture.bmp*sphere.sph", or either one alone.
        let (mut texture, mut sphere, mut sphere_mode) = (None, None, SphereMode::None);
        for file in files.split('*').map(str::trim).filter(|file| !file.is_empty()) {
            let lower = file.to_lowercase();
            if lower.ends_with(".sph") {
                sphere = Some(texture_index(file, &mut model.textures));
                sphere_mode = SphereMode::Multiply;
            } else if lower.ends_with(".spa") {
                sphere = Some(texture_index(file, &mut model.textures));
                sphere_mode = SphereMode::Add;
            } else {
                texture = Some(texture_index(file, &mut model.textures));
            }
        }
        toon_of_material.push(toon);
        model.materials.push(Material {
            diffuse,
            ambient,
            // PMD has no culling flag; MMD draws see-through materials from both sides.
            double_sided: diffuse.w < 1.0,
            edge,
            edge_color: Vec4::new(0.0, 0.0, 0.0, 1.0),
            edge_size: 1.0,
            texture,
            sphere,
            sphere_mode,
            toon: Toon::None,
            index_count,
        });
    }

    let bone_count = usize::from(reader.u16()?);
    for _ in 0..reader.count(bone_count, 39)? {
        let name = reader.shift_jis(20)?;
        let parent = reader.u16()?;
        let _tail = reader.u16()?;
        let _kind = reader.u8()?;
        let _ik_parent = reader.u16()?;
        let position = reader.vec3()?;
        model.bones.push(Bone {
            name,
            english: String::new(),
            position,
            parent: (parent != u16::MAX).then_some(usize::from(parent)),
        });
    }

    let ik_count = usize::from(reader.u16()?);
    for _ in 0..reader.count(ik_count, 11)? {
        reader.skip(4)?;
        let chain = usize::from(reader.u8()?);
        reader.skip(6)?;
        reader.skip(2 * chain)?;
    }

    // Morphs: the "base" morph lists the vertices the others move, by its own numbering.
    let morph_count = usize::from(reader.u16()?);
    let mut base: Vec<usize> = Vec::new();
    for _ in 0..reader.count(morph_count, 25)? {
        let name = reader.shift_jis(20)?;
        let count = reader.u32()? as usize;
        let kind = reader.u8()?;
        let mut offsets = Vec::with_capacity(count.min(reader.remaining() / 16));
        for _ in 0..reader.count(count, 16)? {
            let index = reader.u32()? as usize;
            let offset = reader.vec3()?;
            if kind == 0 {
                base.push(index);
            } else if let Some(&vertex) = base.get(index) {
                offsets.push((vertex, offset));
            }
        }
        if kind != 0 {
            model.morphs.push(Morph {
                name,
                english: String::new(),
                kind: MorphKind::Vertex(offsets),
            });
        }
    }

    // What follows is optional: display lists, English names, toon textures, physics.
    let _ = read_pmd_extras(&mut reader, &mut model, &toon_of_material);
    Ok(model)
}

fn read_pmd_extras(reader: &mut Reader, model: &mut MmdModel, toon_of_material: &[u8]) -> Result<(), String> {
    let morph_display = usize::from(reader.u8()?);
    reader.skip(2 * morph_display)?;
    let bone_frames = usize::from(reader.u8()?);
    reader.skip(50 * bone_frames)?;
    let bone_display = reader.u32()? as usize;
    let bone_display = reader.count(bone_display, 3)?;
    reader.skip(3 * bone_display)?;

    if reader.u8()? == 1 {
        model.english_name = reader.shift_jis(20)?;
        reader.skip(256)?;
        for bone in &mut model.bones {
            bone.english = reader.shift_jis(20)?;
        }
        for morph in &mut model.morphs {
            morph.english = reader.shift_jis(20)?;
        }
        reader.skip(50 * bone_frames)?;
    }

    // Ten toon texture names; materials refer to them by number.
    let mut toons = Vec::with_capacity(10);
    for _ in 0..10 {
        toons.push(reader.shift_jis(100)?);
    }
    for (material, &toon) in model.materials.iter_mut().zip(toon_of_material) {
        material.toon = match toons.get(usize::from(toon)) {
            Some(name) if is_shared_toon(name, toon) => Toon::Shared(toon),
            Some(name) if !name.is_empty() => {
                model.textures.push(name.clone());
                Toon::Texture(model.textures.len() - 1)
            }
            _ => Toon::None,
        };
    }

    let body_count = reader.u32()? as usize;
    let mut bodies = Vec::new();
    for _ in 0..reader.count(body_count, 83)? {
        reader.skip(20)?;
        let bone = reader.u16()?;
        let group = reader.u8()?.min(15);
        let no_collision = reader.u16()?;
        let shape = match reader.u8()? {
            0 => Shape::Sphere,
            1 => Shape::Box,
            _ => Shape::Capsule,
        };
        let size = reader.vec3()?;
        let offset = reader.vec3()?;
        let rotation = reader.vec3()?;
        reader.skip(8)?;
        let angular_damping = reader.f32()?;
        reader.skip(8)?;
        let mode = reader.u8()?;
        // PMD places bodies relative to their bone.
        let bone = (bone != u16::MAX).then_some(usize::from(bone)).filter(|&bone| bone < model.bones.len());
        let origin = bone.map_or(Vec3::ZERO, |bone| model.bones[bone].position);
        bodies.push(RigidBody {
            bone,
            group,
            no_collision,
            shape,
            size,
            position: origin + offset,
            rotation,
            angular_damping,
            dynamic: mode != 0,
        });
    }
    model.bodies = bodies;
    Ok(())
}

/// Whether a PMD toon name is MMD's own `toonNN.bmp` for its slot.
fn is_shared_toon(name: &str, slot: u8) -> bool {
    name.eq_ignore_ascii_case(&format!("toon{:02}.bmp", u32::from(slot) + 1))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Writes a small PMX 2.0 model, with UTF-8 text and 4-byte indices: three bones, one
    /// triangle, one texture, one material, one vertex morph and a group morph.
    pub fn tiny_pmx() -> Vec<u8> {
        let mut out = Vec::new();
        let text = |out: &mut Vec<u8>, text: &str| {
            out.extend_from_slice(&(text.len() as i32).to_le_bytes());
            out.extend_from_slice(text.as_bytes());
        };
        let floats = |out: &mut Vec<u8>, values: &[f32]| {
            for value in values {
                out.extend_from_slice(&value.to_le_bytes());
            }
        };
        let int = |out: &mut Vec<u8>, value: i32| out.extend_from_slice(&value.to_le_bytes());
        out.extend_from_slice(b"PMX ");
        floats(&mut out, &[2.0]);
        out.push(8);
        out.extend_from_slice(&[1, 0, 4, 4, 4, 4, 4, 4]);
        text(&mut out, "テスト");
        text(&mut out, "Test");
        text(&mut out, "comment");
        text(&mut out, "");
        int(&mut out, 3);
        for (i, position) in [[0.0, 10.0, 0.0], [1.0, 10.0, 0.0], [0.0, 11.0, 0.0]].iter().enumerate() {
            floats(&mut out, position);
            floats(&mut out, &[0.0, 0.0, -1.0]);
            floats(&mut out, &[0.0, 0.0]);
            out.push(1);
            int(&mut out, 0);
            int(&mut out, 1);
            floats(&mut out, &[if i == 0 { 1.0 } else { 0.25 }]);
            floats(&mut out, &[1.0]);
        }
        int(&mut out, 3);
        for index in [0, 1, 2] {
            int(&mut out, index);
        }
        int(&mut out, 1);
        text(&mut out, "tex\\skin.png");
        int(&mut out, 1);
        text(&mut out, "肌");
        text(&mut out, "skin");
        floats(&mut out, &[1.0, 0.8, 0.6, 1.0, 0.0, 0.0, 0.0, 5.0, 0.5, 0.4, 0.3]);
        out.push(0x11);
        floats(&mut out, &[0.0, 0.0, 0.0, 1.0, 1.0]);
        int(&mut out, 0);
        int(&mut out, -1);
        out.push(0);
        out.push(1);
        out.push(3);
        text(&mut out, "");
        int(&mut out, 3);
        int(&mut out, 3);
        for (name, position, parent) in [("センター", [0.0, 8.0, 0.0], -1), ("上半身", [0.0, 10.0, 0.0], 0), ("頭", [0.0, 15.0, 0.0], 1)] {
            text(&mut out, name);
            text(&mut out, "");
            floats(&mut out, &position);
            int(&mut out, parent);
            int(&mut out, 0);
            out.extend_from_slice(&0x001Au16.to_le_bytes());
            floats(&mut out, &[0.0, 1.0, 0.0]);
        }
        int(&mut out, 2);
        text(&mut out, "あ");
        text(&mut out, "a");
        out.push(3);
        out.push(1);
        int(&mut out, 1);
        int(&mut out, 2);
        floats(&mut out, &[0.0, -0.5, 0.0]);
        text(&mut out, "group");
        text(&mut out, "");
        out.push(4);
        out.push(0);
        int(&mut out, 1);
        int(&mut out, 0);
        floats(&mut out, &[0.5]);
        // No display frames and no physics.
        int(&mut out, 0);
        int(&mut out, 0);
        out
    }

    #[test]
    fn reads_a_pmx_model() {
        let model = parse(&tiny_pmx()).expect("the model parses");
        assert_eq!(model.name, "テスト");
        assert_eq!(model.vertices.len(), 3);
        assert_eq!(model.vertices[1].bones[..2], [0, 1]);
        assert_eq!(model.vertices[1].weights[..2], [0.25, 0.75]);
        assert_eq!(model.indices, [0, 1, 2]);
        assert_eq!(model.textures, ["tex\\skin.png"]);
        let material = &model.materials[0];
        assert_eq!(material.texture, Some(0));
        assert_eq!(material.toon, Toon::Shared(3));
        assert!(material.double_sided && material.edge);
        assert_eq!(material.index_count, 3);
        assert_eq!(model.bones.len(), 3);
        assert_eq!(model.bones[2].parent, Some(1));
        assert!(matches!(&model.morphs[0].kind, MorphKind::Vertex(offsets) if offsets.len() == 1));
        assert!(matches!(&model.morphs[1].kind, MorphKind::Group(members) if members == &[(0, 0.5)]));
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse(b"glTF").is_err());
        let mut truncated = tiny_pmx();
        truncated.truncate(60);
        assert!(parse(&truncated).is_err());
    }

    #[test]
    fn decodes_shift_jis() {
        // "左足" in Shift-JIS, padded with zeros and junk after the end, as in PMD and VMD.
        assert_eq!(shift_jis(&[0x8D, 0xB6, 0x91, 0xAB, 0, 0xFD, 0xFD]), "左足");
    }
}
