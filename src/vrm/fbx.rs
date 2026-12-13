//! FBX motions: the animated skeleton of an FBX file (version 7, binary or ASCII), read for
//! [`super::capture`], which retargets it. Written from the publicly documented layout of the
//! format and its transform rules.
//!
//! An FBX file is a tree of nodes holding typed values. Its `Objects` are the scene's models
//! (skeleton joints among them), with their transforms as properties, and the animation: a stack
//! of layers of curve nodes, each driving a model's translation, rotation or scaling with one
//! curve per axis. `Connections` link them up, and models to their parents. A model's transform
//! is `T · Roff · Rp · Rpre · R · Rpost⁻¹ · Rp⁻¹ · Soff · Sp · S · Sp⁻¹`, the pre- and
//! post-rotations and the rotation order counting only when the model's rotation is active.
//!
//! The skeleton rests where its skin was bound to it (each skin cluster's link transform), or else
//! where its properties put it. Files also keep a bind pose of their own, but it does not always
//! agree with the skin: Mixamo's turn some joints half round.

use super::capture::{self, Capture, MAX_SECONDS};
use super::motion::Frame;
use super::vmd::FPS;
use glam::{Mat4, Quat, Vec3};
use std::borrow::Cow;
use std::collections::HashMap;

const BINARY_MAGIC: &[u8] = b"Kaydara FBX Binary  \0";
/// FBX time units per second.
const TICKS_PER_SECOND: f64 = 46_186_158_000.0;
/// Limits against broken files.
const MAX_DEPTH: usize = 64;
const MAX_ARRAY: usize = 1 << 26;
/// The arrays read: animation keys, and where joints were when the skin was bound to them.
/// Others, like a mesh's vertices, are skipped.
const WANTED_ARRAYS: [&str; 5] = ["KeyTime", "KeyValueFloat", "KeyAttrFlags", "KeyAttrRefCount", "TransformLink"];
const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
/// The axes of each FBX rotation order, in the order they turn: XYZ, XZY, YZX, YXZ, ZXY, ZYX.
const ORDERS: [[usize; 3]; 6] = [[0, 1, 2], [0, 2, 1], [1, 2, 0], [1, 0, 2], [2, 0, 1], [2, 1, 0]];

/// Samples an FBX motion into motion frames.
pub(super) fn frames(bytes: &[u8]) -> Result<Vec<Frame>, String> {
    let nodes = if bytes.starts_with(BINARY_MAGIC) {
        parse_binary(bytes)?
    } else {
        parse_ascii(&String::from_utf8_lossy(bytes))?
    };
    capture::frames(&Scene::read(&nodes)?)
}

#[derive(Debug, Clone, PartialEq)]
enum Value {
    Int(i64),
    Float(f64),
    Text(String),
    Ints(Vec<i64>),
    Floats(Vec<f64>),
    /// Data nothing here reads.
    Skipped,
}

impl Value {
    fn int(&self) -> Option<i64> {
        match *self {
            Value::Int(value) => Some(value),
            Value::Float(value) if value.fract() == 0.0 => Some(value as i64),
            _ => None,
        }
    }

    fn float(&self) -> Option<f64> {
        match *self {
            Value::Int(value) => Some(value as f64),
            Value::Float(value) => Some(value),
            _ => None,
        }
    }

    fn text(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    fn floats(&self) -> Option<Cow<'_, [f64]>> {
        match self {
            Value::Floats(values) => Some(Cow::Borrowed(values)),
            Value::Ints(values) => Some(Cow::Owned(values.iter().map(|&value| value as f64).collect())),
            _ => None,
        }
    }

    fn ints(&self) -> Option<Cow<'_, [i64]>> {
        match self {
            Value::Ints(values) => Some(Cow::Borrowed(values)),
            Value::Floats(values) => Some(Cow::Owned(values.iter().map(|&value| value as i64).collect())),
            _ => None,
        }
    }
}

/// A node of an FBX file: a name, values, and nodes inside it.
#[derive(Debug, Clone, Default, PartialEq)]
struct Node {
    name: String,
    values: Vec<Value>,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == name)
    }

    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |child| child.name == name)
    }

    /// The first value of the child `name`.
    fn field(&self, name: &str) -> Option<&Value> {
        self.child(name)?.values.first()
    }
}

fn parse_binary(bytes: &[u8]) -> Result<Vec<Node>, String> {
    let version = bytes
        .get(23..27)
        .map(|version| u32::from_le_bytes(le(version)))
        .ok_or("it is cut short")?;
    check_version(version)?;
    let mut reader = Binary {
        bytes,
        at: 27,
        wide: version >= 7500,
    };
    let mut nodes = Vec::new();
    while let Some(node) = reader.node(0)? {
        nodes.push(node);
    }
    Ok(nodes)
}

fn check_version(version: u32) -> Result<(), String> {
    if version < 7000 {
        return Err(format!(
            "it is an FBX {}.{} file; only FBX 7 (2011 and later) can be read",
            version / 1000,
            version % 1000 / 100
        ));
    }
    Ok(())
}

/// The first `N` bytes of `bytes`, which has at least that many.
fn le<const N: usize>(bytes: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    out.copy_from_slice(&bytes[..N]);
    out
}

/// Reads binary FBX: little-endian records, each with where it ends, its values, and the
/// records inside it, closed by an empty record.
struct Binary<'a> {
    bytes: &'a [u8],
    at: usize,
    /// Version 7.5 and later write offsets in 64 bits.
    wide: bool,
}

impl Binary<'_> {
    fn take(&mut self, count: usize) -> Result<&[u8], String> {
        let end = self
            .at
            .checked_add(count)
            .filter(|&end| end <= self.bytes.len())
            .ok_or("it is cut short")?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(le(self.take(4)?)))
    }

    fn offset(&mut self) -> Result<u64, String> {
        Ok(if self.wide {
            u64::from_le_bytes(le(self.take(8)?))
        } else {
            u64::from(self.u32()?)
        })
    }

    /// The next node, or `None` at the end of a list.
    fn node(&mut self, depth: usize) -> Result<Option<Node>, String> {
        if depth > MAX_DEPTH {
            return Err(String::from("its nodes nest too deeply"));
        }
        if self.at >= self.bytes.len() {
            return Ok(None);
        }
        let end = self.offset()?;
        let count = self.offset()?;
        let _length = self.offset()?;
        let name_length = usize::from(self.u8()?);
        if end == 0 {
            return Ok(None);
        }
        let end = usize::try_from(end)
            .ok()
            .filter(|&end| end <= self.bytes.len() && end >= self.at)
            .ok_or("its nodes are corrupt")?;
        let name = String::from_utf8_lossy(self.take(name_length)?).into_owned();
        let mut values = Vec::new();
        for _ in 0..count {
            if self.at >= end {
                return Err(String::from("its nodes are corrupt"));
            }
            values.push(self.value(&name)?);
        }
        let mut children = Vec::new();
        while self.at < end {
            match self.node(depth + 1)? {
                Some(child) => children.push(child),
                None => break,
            }
        }
        self.at = end;
        Ok(Some(Node { name, values, children }))
    }

    fn value(&mut self, node: &str) -> Result<Value, String> {
        let kind = self.u8()?;
        Ok(match kind {
            b'Y' => Value::Int(i64::from(i16::from_le_bytes(le(self.take(2)?)))),
            b'C' => Value::Int(i64::from(self.u8()?)),
            b'I' => Value::Int(i64::from(i32::from_le_bytes(le(self.take(4)?)))),
            b'L' => Value::Int(i64::from_le_bytes(le(self.take(8)?))),
            b'F' => Value::Float(f64::from(f32::from_le_bytes(le(self.take(4)?)))),
            b'D' => Value::Float(f64::from_le_bytes(le(self.take(8)?))),
            b'S' | b'R' => {
                let length = self.u32()? as usize;
                let data = self.take(length)?;
                if kind == b'S' {
                    Value::Text(String::from_utf8_lossy(data).into_owned())
                } else {
                    Value::Skipped
                }
            }
            b'f' | b'd' | b'l' | b'i' | b'b' => self.array(kind, node)?,
            _ => return Err(String::from("it holds a value of an unknown kind")),
        })
    }

    fn array(&mut self, kind: u8, node: &str) -> Result<Value, String> {
        let count = self.u32()? as usize;
        let packed = self.u32()?;
        let length = self.u32()? as usize;
        let data = self.take(length)?;
        if !WANTED_ARRAYS.contains(&node) {
            return Ok(Value::Skipped);
        }
        if count > MAX_ARRAY {
            return Err(String::from("an array is too large"));
        }
        let size = match kind {
            b'f' | b'i' => 4,
            b'd' | b'l' => 8,
            _ => 1,
        };
        let bytes: Cow<[u8]> = match packed {
            0 => Cow::Borrowed(data),
            1 => Cow::Owned(
                miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, count * size)
                    .map_err(|_| "an array does not unpack")?,
            ),
            _ => return Err(String::from("an array is packed in an unknown way")),
        };
        if bytes.len() < count * size {
            return Err(String::from("an array is cut short"));
        }
        let items = bytes.chunks_exact(size).take(count);
        Ok(match kind {
            b'f' => Value::Floats(items.map(|item| f64::from(f32::from_le_bytes(le(item)))).collect()),
            b'd' => Value::Floats(items.map(|item| f64::from_le_bytes(le(item))).collect()),
            b'i' => Value::Ints(items.map(|item| i64::from(i32::from_le_bytes(le(item)))).collect()),
            b'l' => Value::Ints(items.map(|item| i64::from_le_bytes(le(item))).collect()),
            _ => Value::Ints(items.map(|item| i64::from(item[0])).collect()),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// A node's name, written before a colon.
    Key(String),
    Text(String),
    Number(String),
    /// A bare word, like `Y` or `T`.
    Word(String),
    /// `*N`, the length of the array that follows.
    Length,
    Open,
    Close,
    Comma,
}

/// Splits ASCII FBX into tokens, leaving out comments (from `;` to the end of the line).
fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((at, char)) = chars.next() {
        match char {
            _ if char.is_whitespace() => {}
            ';' => {
                while chars.next_if(|&(_, char)| char != '\n').is_some() {}
            }
            '{' => tokens.push(Token::Open),
            '}' => tokens.push(Token::Close),
            ',' => tokens.push(Token::Comma),
            '"' => {
                let mut text = String::new();
                loop {
                    match chars.next() {
                        Some((_, '"')) => break,
                        Some((_, char)) => text.push(char),
                        None => return Err(String::from("a text never ends")),
                    }
                }
                tokens.push(Token::Text(text.replace("&quot;", "\"")));
            }
            '*' => {
                while chars.next_if(|(_, char)| char.is_ascii_digit()).is_some() {}
                tokens.push(Token::Length);
            }
            _ => {
                let mut end = at + char.len_utf8();
                while let Some(&(next, char)) = chars.peek() {
                    if char.is_whitespace() || matches!(char, ',' | '{' | '}' | '"' | ':' | ';') {
                        break;
                    }
                    end = next + char.len_utf8();
                    chars.next();
                }
                let word = text[at..end].to_owned();
                if chars.next_if(|&(_, char)| char == ':').is_some() {
                    tokens.push(Token::Key(word));
                } else if word.parse::<f64>().is_ok() {
                    tokens.push(Token::Number(word));
                } else {
                    tokens.push(Token::Word(word));
                }
            }
        }
    }
    Ok(tokens)
}

fn parse_ascii(text: &str) -> Result<Vec<Node>, String> {
    if !text.trim_start_matches('\u{feff}').trim_start().starts_with(';') && !text.contains("FBXHeaderExtension") {
        return Err(String::from("it is not an FBX file"));
    }
    let mut parser = Ascii {
        tokens: tokens(text)?,
        at: 0,
    };
    let nodes = parser.list(0)?;
    let version = nodes
        .iter()
        .find(|node| node.name == "FBXHeaderExtension")
        .and_then(|header| header.field("FBXVersion"))
        .and_then(Value::int)
        .ok_or("it is not an FBX file")?;
    check_version(u32::try_from(version).unwrap_or(0))?;
    Ok(nodes)
}

/// Reads ASCII FBX: `Name: value, value { children }`, with arrays written `*N { a: values }`.
struct Ascii {
    tokens: Vec<Token>,
    at: usize,
}

impl Ascii {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn list(&mut self, depth: usize) -> Result<Vec<Node>, String> {
        if depth > MAX_DEPTH {
            return Err(String::from("its nodes nest too deeply"));
        }
        let mut nodes = Vec::new();
        loop {
            match self.peek() {
                None if depth == 0 => return Ok(nodes),
                Some(Token::Close) if depth > 0 => {
                    self.at += 1;
                    return Ok(nodes);
                }
                Some(Token::Key(_)) => nodes.push(self.node(depth)?),
                _ => return Err(String::from("its text is not laid out like FBX")),
            }
        }
    }

    fn node(&mut self, depth: usize) -> Result<Node, String> {
        let Some(Token::Key(name)) = self.tokens.get(self.at).cloned() else {
            return Err(String::from("its text is not laid out like FBX"));
        };
        self.at += 1;
        if self.peek() == Some(&Token::Length) {
            self.at += 1;
            if self.peek() != Some(&Token::Open) {
                return Err(String::from("an array has no values"));
            }
            self.at += 1;
            let array = self.list(depth + 1)?;
            let values = array.into_iter().find(|node| node.name == "a").map(|node| node.values).unwrap_or_default();
            let value = if values.iter().all(|value| matches!(value, Value::Int(_))) {
                Value::Ints(values.iter().filter_map(Value::int).collect())
            } else {
                Value::Floats(values.iter().filter_map(Value::float).collect())
            };
            return Ok(Node {
                name,
                values: vec![value],
                children: Vec::new(),
            });
        }
        let mut values = Vec::new();
        while let Some(value) = self.value() {
            values.push(value);
            if self.peek() != Some(&Token::Comma) {
                break;
            }
            self.at += 1;
        }
        let mut children = Vec::new();
        if self.peek() == Some(&Token::Open) {
            self.at += 1;
            children = self.list(depth + 1)?;
        }
        Ok(Node { name, values, children })
    }

    fn value(&mut self) -> Option<Value> {
        let value = match self.peek()? {
            Token::Text(text) | Token::Word(text) => Value::Text(text.clone()),
            Token::Number(number) => match number.parse::<i64>() {
                Ok(int) => Value::Int(int),
                Err(_) => Value::Float(number.parse().ok()?),
            },
            _ => return None,
        };
        self.at += 1;
        Some(value)
    }
}

/// A model's transform, apart from what the animation changes.
#[derive(Debug, Clone)]
struct Transform {
    translation: Vec3,
    /// Euler angles, in degrees.
    rotation: Vec3,
    scaling: Vec3,
    order: [usize; 3],
    pre: Quat,
    post_inverse: Quat,
    rotation_offset: Vec3,
    rotation_pivot: Vec3,
    scaling_offset: Vec3,
    scaling_pivot: Vec3,
}

impl Transform {
    fn read(properties: &HashMap<String, Vec<f64>>) -> Transform {
        let vector = |name: &str, default: Vec3| {
            properties
                .get(name)
                .filter(|values| values.len() >= 3)
                .map_or(default, |values| Vec3::new(values[0] as f32, values[1] as f32, values[2] as f32))
        };
        let active = properties.get("RotationActive").and_then(|values| values.first()).is_some_and(|&value| value != 0.0);
        let (order, pre, post) = if active {
            let order = properties
                .get("RotationOrder")
                .and_then(|values| values.first())
                .and_then(|&order| ORDERS.get(order as usize))
                .copied()
                .unwrap_or(ORDERS[0]);
            (order, vector("PreRotation", Vec3::ZERO), vector("PostRotation", Vec3::ZERO))
        } else {
            (ORDERS[0], Vec3::ZERO, Vec3::ZERO)
        };
        Transform {
            translation: vector("Lcl Translation", Vec3::ZERO),
            rotation: vector("Lcl Rotation", Vec3::ZERO),
            scaling: vector("Lcl Scaling", Vec3::ONE),
            order,
            pre: euler(pre, ORDERS[0]),
            post_inverse: euler(post, ORDERS[0]).inverse(),
            rotation_offset: vector("RotationOffset", Vec3::ZERO),
            rotation_pivot: vector("RotationPivot", Vec3::ZERO),
            scaling_offset: vector("ScalingOffset", Vec3::ZERO),
            scaling_pivot: vector("ScalingPivot", Vec3::ZERO),
        }
    }

    /// The model's matrix relative to its parent, with this translation, rotation (degrees)
    /// and scaling.
    fn matrix(&self, translation: Vec3, rotation: Vec3, scaling: Vec3) -> Mat4 {
        Mat4::from_translation(translation + self.rotation_offset + self.rotation_pivot)
            * Mat4::from_quat(self.pre * euler(rotation, self.order) * self.post_inverse)
            * Mat4::from_translation(self.scaling_offset + self.scaling_pivot - self.rotation_pivot)
            * Mat4::from_scale(scaling)
            * Mat4::from_translation(-self.scaling_pivot)
    }
}

/// The rotation of Euler angles in degrees, turning about the axes of `order` in turn.
fn euler(degrees: Vec3, order: [usize; 3]) -> Quat {
    let turn = |axis: usize| Quat::from_axis_angle(AXES[axis], degrees[axis].to_radians());
    turn(order[2]) * turn(order[1]) * turn(order[0])
}

/// An animation curve: values at times, each held until the next key or blended linearly to it.
#[derive(Debug, Clone)]
struct Curve {
    /// In seconds.
    times: Vec<f64>,
    values: Vec<f32>,
    /// Whether each key holds its value until the next.
    held: Vec<bool>,
}

impl Curve {
    fn read(node: &Node) -> Option<Curve> {
        let times: Vec<f64> = node
            .field("KeyTime")?
            .ints()?
            .iter()
            .map(|&ticks| ticks as f64 / TICKS_PER_SECOND)
            .collect();
        let values: Vec<f32> = node.field("KeyValueFloat")?.floats()?.iter().map(|&value| value as f32).collect();
        if times.is_empty() || values.len() < times.len() || values.iter().any(|value| !value.is_finite()) {
            return None;
        }
        // Each interpolation flag covers the next so many keys; constant ones hold their value.
        let flags = node.field("KeyAttrFlags").and_then(Value::ints).unwrap_or_default();
        let counts = node.field("KeyAttrRefCount").and_then(Value::ints).unwrap_or_default();
        let mut held = Vec::with_capacity(times.len());
        for (&flag, &count) in flags.iter().zip(counts.iter()) {
            let count = usize::try_from(count).unwrap_or(0).min(times.len() - held.len());
            held.extend(std::iter::repeat(flag & 0x2 != 0).take(count));
        }
        held.resize(times.len(), false);
        Some(Curve { times, values, held })
    }

    fn at(&self, time: f64) -> f32 {
        let next = self.times.partition_point(|&at| at <= time);
        if next == 0 {
            return self.values[0];
        }
        let key = next - 1;
        if next == self.times.len() || self.held[key] {
            return self.values[key];
        }
        let span = self.times[next] - self.times[key];
        let t = if span > 0.0 { ((time - self.times[key]) / span).clamp(0.0, 1.0) as f32 } else { 0.0 };
        self.values[key] + (self.values[next] - self.values[key]) * t
    }

    fn span(&self) -> (f64, f64) {
        (self.times[0], self.times[self.times.len() - 1])
    }
}

/// One model of the scene, in the order the capture lists them.
#[derive(Debug, Clone)]
struct Joint {
    name: String,
    parent: Option<usize>,
    transform: Transform,
    /// Curves for each axis of the translation, the rotation and the scaling.
    curves: [[Option<Curve>; 3]; 3],
    end: Option<Vec3>,
}

/// The animated models of an FBX file.
#[derive(Debug, Clone)]
struct Scene {
    joints: Vec<Joint>,
    rest: Vec<(Quat, Vec3)>,
    /// Seconds.
    start: f64,
    frames: usize,
}

/// A connection: `child` belongs to `parent`, or drives its `property`.
struct Link<'a> {
    child: i64,
    parent: i64,
    property: Option<&'a str>,
}

/// The numbers of a node's properties, by name: `P: "name", "type", "label", "flags", values`.
fn properties(node: &Node, into: &mut HashMap<String, Vec<f64>>) {
    for property in node.child("Properties70").into_iter().flat_map(|properties| properties.children_named("P")) {
        if let Some(name) = property.values.first().and_then(Value::text) {
            into.insert(name.to_owned(), property.values.iter().skip(4).filter_map(Value::float).collect());
        }
    }
}

/// An object's name without its class: `Hips\0\x01Model` in binary files, `Model::Hips` in
/// ASCII ones.
fn object_name(raw: &str) -> &str {
    if let Some((name, _)) = raw.split_once("\u{0}\u{1}") {
        name
    } else if let Some((_, name)) = raw.split_once("::") {
        name
    } else {
        raw
    }
}

impl Scene {
    fn read(nodes: &[Node]) -> Result<Scene, String> {
        let objects = nodes.iter().find(|node| node.name == "Objects").ok_or("it has no objects")?;
        let by_id: HashMap<i64, &Node> = objects
            .children
            .iter()
            .filter_map(|object| Some((object.values.first()?.int()?, object)))
            .collect();
        let kind = |id: i64| by_id.get(&id).map(|object| object.name.as_str());
        let links: Vec<Link> = nodes
            .iter()
            .filter(|node| node.name == "Connections")
            .flat_map(|connections| connections.children_named("C"))
            .filter_map(|link| {
                Some(Link {
                    child: link.values.get(1)?.int()?,
                    parent: link.values.get(2)?.int()?,
                    property: link.values.get(3).and_then(Value::text),
                })
            })
            .collect();
        let mut by_parent: HashMap<i64, Vec<&Link>> = HashMap::new();
        let mut by_child: HashMap<i64, Vec<&Link>> = HashMap::new();
        for link in &links {
            by_parent.entry(link.parent).or_default().push(link);
            by_child.entry(link.child).or_default().push(link);
        }

        // Defaults for model properties, from the file's template.
        let mut defaults = HashMap::new();
        for definitions in nodes.iter().filter(|node| node.name == "Definitions") {
            for object_type in definitions.children_named("ObjectType") {
                if object_type.values.first().and_then(Value::text) == Some("Model") {
                    for template in object_type.children_named("PropertyTemplate") {
                        properties(template, &mut defaults);
                    }
                }
            }
        }

        // The models, each after its parent.
        let models: Vec<(i64, &Node)> = objects
            .children_named("Model")
            .filter_map(|model| Some((model.values.first()?.int()?, model)))
            .collect();
        if models.is_empty() {
            return Err(String::from("it has no skeleton"));
        }
        let parent_of = |id: i64| {
            by_child.get(&id).into_iter().flatten().find_map(|link| {
                (link.property.is_none() && kind(link.parent) == Some("Model")).then_some(link.parent)
            })
        };
        let mut order: Vec<usize> = Vec::with_capacity(models.len());
        let mut placed: HashMap<i64, usize> = HashMap::new();
        let mut pending: Vec<usize> = (0..models.len()).rev().collect();
        // Roots first, then children as their parents are placed; models in a loop of parents
        // are left out.
        let mut progress = true;
        while progress {
            progress = false;
            pending.retain(|&index| {
                let id = models[index].0;
                let ready = parent_of(id).map_or(true, |parent| placed.contains_key(&parent) || !by_id.contains_key(&parent));
                if ready {
                    placed.insert(id, order.len());
                    order.push(index);
                    progress = true;
                }
                !ready
            });
        }

        let mut joints: Vec<Joint> = order
            .iter()
            .map(|&index| {
                let (id, model) = models[index];
                let mut props = defaults.clone();
                properties(model, &mut props);
                Joint {
                    name: object_name(model.values.get(1).and_then(Value::text).unwrap_or("")).to_owned(),
                    parent: parent_of(id).and_then(|parent| placed.get(&parent).copied()),
                    transform: Transform::read(&props),
                    curves: Default::default(),
                    end: None,
                }
            })
            .collect();

        // The animation: the first layer of a stack that animates something (files often start
        // with an empty stack), or else every curve node there is.
        let curve_nodes_of = |parent: i64| -> Vec<i64> {
            by_parent
                .get(&parent)
                .into_iter()
                .flatten()
                .filter(|link| kind(link.child) == Some("AnimationCurveNode"))
                .map(|link| link.child)
                .collect()
        };
        let animated = objects.children_named("AnimationStack").find_map(|stack| {
            let stack = stack.values.first()?.int()?;
            by_parent.get(&stack)?.iter().find_map(|link| {
                let nodes = (kind(link.child) == Some("AnimationLayer")).then(|| curve_nodes_of(link.child))?;
                (!nodes.is_empty()).then_some((stack, nodes))
            })
        });
        let (stack, curve_nodes) = match animated {
            Some((stack, nodes)) => (Some(stack), nodes),
            None => (
                None,
                objects
                    .children_named("AnimationCurveNode")
                    .filter_map(|node| node.values.first()?.int())
                    .collect(),
            ),
        };
        let mut span: Option<(f64, f64)> = None;
        for curve_node in curve_nodes {
            for target in by_child.get(&curve_node).into_iter().flatten() {
                let channel = match target.property {
                    Some("Lcl Translation") => 0,
                    Some("Lcl Rotation") => 1,
                    Some("Lcl Scaling") => 2,
                    _ => continue,
                };
                let Some(&joint) = placed.get(&target.parent) else {
                    continue;
                };
                for link in by_parent.get(&curve_node).into_iter().flatten() {
                    let axis = match link.property {
                        Some("d|X") => 0,
                        Some("d|Y") => 1,
                        Some("d|Z") => 2,
                        _ => continue,
                    };
                    let Some(curve) = by_id.get(&link.child).and_then(|node| Curve::read(node)) else {
                        continue;
                    };
                    let (first, last) = curve.span();
                    span = Some(span.map_or((first, last), |(start, stop)| (start.min(first), stop.max(last))));
                    joints[joint].curves[channel][axis] = Some(curve);
                }
            }
        }
        let (mut start, mut stop) = span.ok_or("it has no animation")?;
        // The stack's own range, if it gives one.
        if let Some(stack) = stack.and_then(|stack| by_id.get(&stack)) {
            let mut range = HashMap::new();
            properties(stack, &mut range);
            let time = |name: &str| range.get(name).and_then(|values| values.first()).map(|&ticks| ticks / TICKS_PER_SECOND);
            if let (Some(from), Some(to)) = (time("LocalStart"), time("LocalStop")) {
                if to > from {
                    (start, stop) = (from, to);
                }
            }
        }

        // The rest pose: where the skin was bound to a joint, or else where its properties put it.
        let mut bind: HashMap<i64, Mat4> = HashMap::new();
        for cluster in objects.children_named("Deformer") {
            if cluster.values.get(2).and_then(Value::text) != Some("Cluster") {
                continue;
            }
            let (Some(id), Some(matrix)) = (cluster.values.first().and_then(Value::int), cluster.field("TransformLink").and_then(Value::floats)) else {
                continue;
            };
            let Some(joint) = by_parent.get(&id).into_iter().flatten().find(|link| kind(link.child) == Some("Model")) else {
                continue;
            };
            if matrix.len() == 16 && matrix.iter().all(|value| value.is_finite()) {
                let columns: [f32; 16] = std::array::from_fn(|index| matrix[index] as f32);
                bind.entry(joint.child).or_insert(Mat4::from_cols_array(&columns));
            }
        }
        let mut rest_matrices: Vec<Mat4> = Vec::with_capacity(joints.len());
        for (joint, &index) in joints.iter().zip(&order) {
            let matrix = bind.get(&models[index].0).copied().unwrap_or_else(|| {
                let transform = &joint.transform;
                let local = transform.matrix(transform.translation, transform.rotation, transform.scaling);
                joint.parent.map_or(local, |parent| rest_matrices[parent] * local)
            });
            rest_matrices.push(matrix);
        }
        let rest: Vec<(Quat, Vec3)> = rest_matrices.iter().map(decompose).collect();

        // A joint with one child that ends the chain has that child as its end, like a BVH end
        // site: the tips of the toes, or the top of the head.
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); joints.len()];
        for (index, joint) in joints.iter().enumerate() {
            if let Some(parent) = joint.parent {
                children[parent].push(index);
            }
        }
        for (index, joint) in joints.iter_mut().enumerate() {
            if let [child] = children[index][..] {
                if children[child].is_empty() {
                    joint.end = Some(rest[index].0.inverse() * (rest[child].1 - rest[index].1));
                }
            }
        }

        let frames = ((stop - start).min(MAX_SECONDS) * f64::from(FPS) + 0.01).floor() as usize + 1;
        Ok(Scene {
            joints,
            rest,
            start,
            frames,
        })
    }
}

/// A matrix's rotation and translation.
fn decompose(matrix: &Mat4) -> (Quat, Vec3) {
    let (_, rotation, translation) = matrix.to_scale_rotation_translation();
    let rotation = if rotation.is_finite() { rotation.normalize() } else { Quat::IDENTITY };
    (rotation, translation)
}

impl Capture for Scene {
    fn joint_count(&self) -> usize {
        self.joints.len()
    }

    fn name(&self, joint: usize) -> &str {
        &self.joints[joint].name
    }

    fn parent(&self, joint: usize) -> Option<usize> {
        self.joints[joint].parent
    }

    fn end(&self, joint: usize) -> Option<Vec3> {
        self.joints[joint].end
    }

    fn rest(&self) -> Vec<(Quat, Vec3)> {
        self.rest.clone()
    }

    fn frame_count(&self) -> usize {
        self.frames
    }

    fn frame_time(&self) -> f64 {
        1.0 / f64::from(FPS)
    }

    fn pose(&self, frame: usize, world: &mut Vec<(Quat, Vec3)>) {
        let time = self.start + frame as f64 / f64::from(FPS);
        let mut matrices: Vec<Mat4> = Vec::with_capacity(self.joints.len());
        for joint in &self.joints {
            let transform = &joint.transform;
            let animated = |channel: usize, resting: Vec3| {
                Vec3::from_array(std::array::from_fn(|axis| {
                    joint.curves[channel][axis].as_ref().map_or(resting[axis], |curve| curve.at(time))
                }))
            };
            let local = transform.matrix(
                animated(0, transform.translation),
                animated(1, transform.rotation),
                animated(2, transform.scaling),
            );
            matrices.push(joint.parent.map_or(local, |parent| matrices[parent] * local));
        }
        world.clear();
        world.extend(matrices.iter().map(decompose));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vrm::bvh::tests::{cmu_skeleton, frame, pointing, write as write_bvh, J, LEFT_ARM, STANDING, STRAIGHT_LEGS};
    use crate::vrm::humanoid::Bone;
    use glam::EulerRot;
    use std::path::Path;

    fn node(name: &str, values: Vec<Value>, children: Vec<Node>) -> Node {
        Node {
            name: name.to_owned(),
            values,
            children,
        }
    }

    fn text(text: &str) -> Value {
        Value::Text(text.to_owned())
    }

    /// `P: "name", "type", "label", "flags", numbers`.
    fn property(name: &str, numbers: &[f64]) -> Node {
        let mut values = vec![text(name), text(""), text(""), text("")];
        values.extend(numbers.iter().map(|&number| Value::Float(number)));
        node("P", values, Vec::new())
    }

    fn link(child: i64, parent: i64, property: Option<&str>) -> Node {
        let mut values = vec![text(if property.is_some() { "OP" } else { "OO" }), Value::Int(child), Value::Int(parent)];
        values.extend(property.map(text));
        node("C", values, Vec::new())
    }

    /// How a file names objects: `Hips\0\x01Model` in binary files, `Model::Hips` in ASCII.
    #[derive(Clone, Copy)]
    enum Format {
        Binary,
        Ascii,
    }

    fn name(format: Format, name: &str, class: &str) -> Value {
        match format {
            Format::Binary => text(&format!("{name}\u{0}\u{1}{class}")),
            Format::Ascii => text(&format!("{class}::{name}")),
        }
    }

    /// The rest rotation of each joint of the test skeleton: turned every which way, as joint
    /// orients leave them in many files.
    fn resting(joint: usize) -> Quat {
        let j = joint as f32;
        Quat::from_euler(EulerRot::XYZ, 0.3 * j, -0.2 * j + 0.1, 0.15 * j)
    }

    /// The FBX version of a test skeleton and its BVH frames (30 per second): each joint resting
    /// turned and carrying that turn as its pre-rotation, every other joint in ZXY order, under
    /// a node that scales the skeleton 100 times and lays it down. Models are listed backwards.
    /// With `skin`, the skeleton rests where a skin was bound to it, its properties hold the
    /// first frame instead, and a bind pose of the file's own turns every joint half round, as
    /// Mixamo's do.
    fn scene(joints: &[J], frames: &[Vec<f32>], format: Format, skin: bool) -> Vec<Node> {
        const ROOT: i64 = 900;
        const STACK: i64 = 901;
        const LAYER: i64 = 902;
        let id = |joint: usize| 1000 + joint as i64;
        let mut objects = Vec::new();
        let mut links = vec![link(ROOT, 0, None), link(LAYER, STACK, None)];
        objects.push(node(
            "Model",
            vec![Value::Int(ROOT), name(format, "Armature", "Model"), text("Null")],
            vec![node(
                "Properties70",
                Vec::new(),
                vec![property("Lcl Rotation", &[-90.0, 0.0, 0.0]), property("Lcl Scaling", &[100.0, 100.0, 100.0])],
            )],
        ));
        objects.push(node("AnimationStack", vec![Value::Int(STACK), name(format, "Take", "AnimStack"), text("")], Vec::new()));
        objects.push(node("AnimationLayer", vec![Value::Int(LAYER), name(format, "Base", "AnimLayer"), text("")], Vec::new()));

        let local_rotation = |joint: usize, values: &[f32]| {
            let [z, y, x] = [0, 1, 2].map(|axis| values[3 + 3 * joint + axis].to_radians());
            Quat::from_rotation_z(z) * Quat::from_rotation_y(y) * Quat::from_rotation_x(x)
        };
        // The FBX rotation that turns a joint as its BVH rotation does, from its turned rest.
        let euler_angles = |joint: usize, values: &[f32]| {
            let rotation = resting(joint).inverse() * local_rotation(joint, values) * resting(joint);
            let degrees = |(a, b, c): (f32, f32, f32)| [a, b, c].map(f32::to_degrees);
            if joint % 2 == 1 {
                // ZXY: Y · X · Z.
                let [y, x, z] = degrees(rotation.to_euler(EulerRot::YXZ));
                [x, y, z]
            } else {
                let [z, y, x] = degrees(rotation.to_euler(EulerRot::ZYX));
                [x, y, z]
            }
        };
        let mut curve_id = 5000;
        let mut models = Vec::new();
        let mut poses = Vec::new();
        let mut clusters = Vec::new();
        let mut rest_world = vec![(Quat::IDENTITY, Vec3::ZERO); joints.len()];
        let mut ends = Vec::new();
        for (joint, J(joint_name, parent, offset, end)) in joints.iter().enumerate() {
            let parent_rest = parent.map_or(Quat::IDENTITY, resting);
            let translation = parent_rest.inverse() * Vec3::from_array(*offset);
            let pre = parent_rest.inverse() * resting(joint);
            let (pre_x, pre_y, pre_z) = pre.to_euler(EulerRot::ZYX);
            let static_rotation = if skin { euler_angles(joint, &frames[0]) } else { [0.0; 3] };
            let mut properties = vec![
                property("Lcl Translation", &translation.to_array().map(f64::from)),
                property("PreRotation", &[pre_z, pre_y, pre_x].map(|angle| f64::from(angle.to_degrees()))),
                property("Lcl Rotation", &static_rotation.map(f64::from)),
            ];
            if joint % 2 == 1 {
                properties.push(property("RotationOrder", &[4.0]));
            }
            models.push(node(
                "Model",
                vec![Value::Int(id(joint)), name(format, joint_name, "Model"), text("LimbNode")],
                vec![node("Properties70", Vec::new(), properties)],
            ));
            links.push(link(id(joint), parent.map_or(ROOT, id), None));
            // An end site becomes a joint of its own at the end of the chain.
            if let Some(end) = end {
                let end_id = 2000 + joint as i64;
                let translation = resting(joint).inverse() * Vec3::from_array(*end);
                ends.push(node(
                    "Model",
                    vec![Value::Int(end_id), name(format, &format!("{joint_name}_End"), "Model"), text("LimbNode")],
                    vec![node("Properties70", Vec::new(), vec![property("Lcl Translation", &translation.to_array().map(f64::from))])],
                ));
                links.push(link(end_id, id(joint), None));
            }

            let (parent_world, parent_position) = parent.map_or((Quat::IDENTITY, Vec3::ZERO), |parent| rest_world[parent]);
            rest_world[joint] = (parent_world * pre, parent_position + parent_world * translation);
            if skin {
                let root = Mat4::from_scale(Vec3::splat(100.0)) * Mat4::from_rotation_x((-90f32).to_radians());
                let matrix = root * Mat4::from_rotation_translation(rest_world[joint].0, rest_world[joint].1);
                let cluster = 3000 + joint as i64;
                clusters.push(node(
                    "Deformer",
                    vec![Value::Int(cluster), name(format, &format!("Cluster {joint_name}"), "SubDeformer"), text("Cluster")],
                    vec![node("TransformLink", vec![Value::Floats(matrix.to_cols_array().map(f64::from).to_vec())], Vec::new())],
                ));
                links.push(link(id(joint), cluster, None));
                let wrong = matrix * Mat4::from_rotation_z(std::f32::consts::PI);
                poses.push(node(
                    "PoseNode",
                    Vec::new(),
                    vec![
                        node("Node", vec![Value::Int(id(joint))], Vec::new()),
                        node("Matrix", vec![Value::Floats(wrong.to_cols_array().map(f64::from).to_vec())], Vec::new()),
                    ],
                ));
            }

            // Curves: the root's position, and every joint's rotation.
            let times: Vec<i64> = (0..frames.len() as i64).map(|index| index * 1_539_538_600).collect();
            let mut channels = vec![("Lcl Rotation", (0..3).map(|axis| frames.iter().map(|values| f64::from(euler_angles(joint, values)[axis])).collect::<Vec<_>>()).collect::<Vec<_>>())];
            if parent.is_none() {
                channels.push(("Lcl Translation", (0..3).map(|axis| frames.iter().map(|values| f64::from(values[axis])).collect()).collect()));
            }
            for (target, axes) in channels {
                let curve_node = curve_id;
                curve_id += 1;
                objects.push(node("AnimationCurveNode", vec![Value::Int(curve_node), name(format, "R", "AnimCurveNode"), text("")], Vec::new()));
                links.push(link(curve_node, LAYER, None));
                links.push(link(curve_node, id(joint), Some(target)));
                for (axis, values) in ["d|X", "d|Y", "d|Z"].into_iter().zip(axes) {
                    let curve = curve_id;
                    curve_id += 1;
                    objects.push(node(
                        "AnimationCurve",
                        vec![Value::Int(curve), name(format, "", "AnimCurve"), text("")],
                        vec![
                            node("KeyTime", vec![Value::Ints(times.clone())], Vec::new()),
                            node("KeyValueFloat", vec![Value::Floats(values)], Vec::new()),
                            node("KeyAttrFlags", vec![Value::Ints(vec![0x4])], Vec::new()),
                            node("KeyAttrRefCount", vec![Value::Ints(vec![frames.len() as i64])], Vec::new()),
                        ],
                    ));
                    links.push(link(curve, curve_node, Some(axis)));
                }
            }
        }
        models.extend(ends);
        models.reverse();
        objects.extend(models);
        objects.extend(clusters);
        if skin {
            let mut pose = vec![node("Type", vec![text("BindPose")], Vec::new())];
            pose.extend(poses);
            objects.push(node("Pose", vec![Value::Int(800), name(format, "BIND_POSES", "Pose"), text("BindPose")], pose));
        }
        let template = node(
            "PropertyTemplate",
            vec![text("FbxNode")],
            vec![node("Properties70", Vec::new(), vec![property("RotationActive", &[1.0])])],
        );
        vec![
            node("FBXHeaderExtension", Vec::new(), vec![node("FBXVersion", vec![Value::Int(7400)], Vec::new())]),
            node("Definitions", Vec::new(), vec![node("ObjectType", vec![text("Model")], vec![template])]),
            node("Objects", Vec::new(), objects),
            node("Connections", Vec::new(), links),
        ]
    }

    /// Writes nodes as binary FBX, packing key values with zlib.
    fn binary(nodes: &[Node], version: u32) -> Vec<u8> {
        fn write(out: &mut Vec<u8>, node: &Node, wide: bool) {
            let start = out.len();
            let size = if wide { 8 } else { 4 };
            out.resize(start + 3 * size, 0);
            out.push(node.name.len() as u8);
            out.extend_from_slice(node.name.as_bytes());
            let values_start = out.len();
            for value in &node.values {
                match value {
                    Value::Int(int) => {
                        out.push(b'L');
                        out.extend_from_slice(&int.to_le_bytes());
                    }
                    Value::Float(float) => {
                        out.push(b'D');
                        out.extend_from_slice(&float.to_le_bytes());
                    }
                    Value::Text(text) => {
                        out.push(b'S');
                        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
                        out.extend_from_slice(text.as_bytes());
                    }
                    Value::Ints(ints) => {
                        out.push(b'l');
                        out.extend_from_slice(&(ints.len() as u32).to_le_bytes());
                        out.extend_from_slice(&0u32.to_le_bytes());
                        out.extend_from_slice(&(ints.len() as u32 * 8).to_le_bytes());
                        ints.iter().for_each(|int| out.extend_from_slice(&int.to_le_bytes()));
                    }
                    Value::Floats(floats) => {
                        let data: Vec<u8> = floats.iter().flat_map(|&float| (float as f32).to_le_bytes()).collect();
                        let packed = miniz_oxide::deflate::compress_to_vec_zlib(&data, 6);
                        out.push(b'f');
                        out.extend_from_slice(&(floats.len() as u32).to_le_bytes());
                        out.extend_from_slice(&1u32.to_le_bytes());
                        out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
                        out.extend_from_slice(&packed);
                    }
                    Value::Skipped => unreachable!(),
                }
            }
            let values_length = out.len() - values_start;
            if !node.children.is_empty() {
                for child in &node.children {
                    write(out, child, wide);
                }
                out.extend(std::iter::repeat(0).take(3 * size + 1));
            }
            let end = out.len();
            for (index, number) in [end, node.values.len(), values_length].into_iter().enumerate() {
                let at = start + index * size;
                if wide {
                    out[at..at + 8].copy_from_slice(&(number as u64).to_le_bytes());
                } else {
                    out[at..at + 4].copy_from_slice(&(number as u32).to_le_bytes());
                }
            }
        }
        let mut out = BINARY_MAGIC.to_vec();
        out.extend_from_slice(&[0x1a, 0x00]);
        out.extend_from_slice(&version.to_le_bytes());
        for node in nodes {
            write(&mut out, node, version >= 7500);
        }
        out.extend(std::iter::repeat(0).take(if version >= 7500 { 25 } else { 13 }));
        out
    }

    /// Writes nodes as ASCII FBX.
    fn ascii(nodes: &[Node]) -> String {
        fn write(out: &mut String, node: &Node, depth: usize) {
            let indent = "\t".repeat(depth);
            let value = |value: &Value| match value {
                Value::Int(int) => int.to_string(),
                Value::Float(float) => float.to_string(),
                Value::Text(text) => format!("\"{text}\""),
                _ => unreachable!(),
            };
            match node.values.first() {
                Some(Value::Ints(ints)) => {
                    let list: Vec<String> = ints.iter().map(i64::to_string).collect();
                    out.push_str(&format!("{indent}{}: *{} {{\n{indent}\ta: {}\n{indent}}}\n", node.name, ints.len(), list.join(",")));
                    return;
                }
                Some(Value::Floats(floats)) => {
                    let list: Vec<String> = floats.iter().map(f64::to_string).collect();
                    out.push_str(&format!("{indent}{}: *{} {{\n{indent}\ta: {}\n{indent}}}\n", node.name, floats.len(), list.join(",")));
                    return;
                }
                _ => {}
            }
            let values: Vec<String> = node.values.iter().map(value).collect();
            out.push_str(&format!("{indent}{}: {}", node.name, values.join(", ")));
            if node.children.is_empty() {
                out.push('\n');
            } else {
                out.push_str(" {\n");
                for child in &node.children {
                    write(out, child, depth + 1);
                }
                out.push_str(&format!("{indent}}}\n"));
            }
        }
        let mut out = String::from("; FBX 7.4.0 project file\n; ----\n\n");
        for node in nodes {
            write(&mut out, node, 0);
        }
        out
    }

    /// A dance on the test skeleton: turning and swaying, the left arm waving.
    fn dance(joints: &[J]) -> Vec<Vec<f32>> {
        (0..40)
            .map(|index| {
                let t = index as f32 / 30.0;
                let mut turns = STRAIGHT_LEGS.to_vec();
                turns.push((0, [5.0 * (t * 6.0).sin(), 40.0 * t, 3.0 * (t * 4.0).cos()]));
                turns.push((LEFT_ARM, [-60.0 + 30.0 * (t * 8.0).sin(), 10.0, 20.0 * t]));
                turns.push((13, [0.0, 15.0 * (t * 5.0).sin(), 8.0]));
                frame(joints.len(), [2.0 * t, STANDING - 0.5 * (t * 9.0).sin().abs(), 0.0], &turns)
            })
            .collect()
    }

    fn assert_same(expected: &[Frame], got: &[Frame], what: &str) {
        assert_eq!(expected.len(), got.len(), "{what}");
        for (index, (a, b)) in expected.iter().zip(got).enumerate() {
            for &bone in Bone::ALL {
                let (a, b) = (a.rotations[bone.index()], b.rotations[bone.index()]);
                assert!(a.angle_between(b) < 2e-3, "{what}, frame {index}, {bone:?}: {a} != {b}");
            }
            assert!(a.hips.abs_diff_eq(b.hips, 1e-3), "{what}, frame {index}: {} != {}", a.hips, b.hips);
        }
    }

    #[test]
    fn reads_the_same_dance_as_the_bvh_file_does() {
        let joints = cmu_skeleton();
        let frames = dance(&joints);
        let expected = crate::vrm::bvh::frames(write_bvh(&joints, &frames, 1.0 / 30.0).as_bytes()).unwrap();
        for (what, bytes) in [
            ("binary 7.4", binary(&scene(&joints, &frames, Format::Binary, false), 7400)),
            ("binary 7.5 with a skin", binary(&scene(&joints, &frames, Format::Binary, true), 7500)),
            ("ASCII", ascii(&scene(&joints, &frames, Format::Ascii, false)).into_bytes()),
            ("ASCII with a skin", ascii(&scene(&joints, &frames, Format::Ascii, true)).into_bytes()),
        ] {
            let got = super::frames(&bytes).unwrap_or_else(|err| panic!("{what}: {err}"));
            assert_same(&expected, &got, what);
        }
        // The arm really moves.
        let arm = pointing(&expected[10], Bone::LeftUpperArm, Vec3::X);
        assert!(arm.y < -0.3, "{arm}");
    }

    #[test]
    fn pre_rotations_count_only_when_the_rotation_is_active() {
        let mut properties = HashMap::new();
        properties.insert(String::from("PreRotation"), vec![90.0, 0.0, 0.0]);
        properties.insert(String::from("RotationOrder"), vec![5.0]);
        let inactive = Transform::read(&properties);
        assert!(inactive.pre.angle_between(Quat::IDENTITY) < 1e-6);
        assert_eq!(inactive.order, ORDERS[0]);
        properties.insert(String::from("RotationActive"), vec![1.0]);
        let active = Transform::read(&properties);
        assert!(active.pre.angle_between(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)) < 1e-3);
        assert_eq!(active.order, ORDERS[5]);
        // ZYX turns about Z first: (90°, 0, 90°) points X up the Y axis, then about X onto Z.
        let turned = euler(Vec3::new(90.0, 0.0, 90.0), ORDERS[5]) * Vec3::X;
        assert!(turned.abs_diff_eq(Vec3::Z, 1e-5), "{turned}");
    }

    #[test]
    fn curves_hold_or_blend_between_keys() {
        let curve = node(
            "AnimationCurve",
            vec![Value::Int(1)],
            vec![
                node("KeyTime", vec![Value::Ints(vec![0, 46_186_158_000, 92_372_316_000])], Vec::new()),
                node("KeyValueFloat", vec![Value::Floats(vec![0.0, 10.0, 20.0])], Vec::new()),
                // The first key holds its value, the others blend.
                node("KeyAttrFlags", vec![Value::Ints(vec![0x2, 0x4])], Vec::new()),
                node("KeyAttrRefCount", vec![Value::Ints(vec![1, 2])], Vec::new()),
            ],
        );
        let curve = Curve::read(&curve).unwrap();
        assert_eq!(curve.at(-1.0), 0.0);
        assert_eq!(curve.at(0.5), 0.0);
        assert!((curve.at(1.5) - 15.0).abs() < 1e-4);
        assert_eq!(curve.at(9.0), 20.0);
    }

    #[test]
    fn refuses_what_it_cannot_read_and_never_crashes() {
        let joints = cmu_skeleton();
        let frames = dance(&joints);
        let bytes = binary(&scene(&joints, &frames, Format::Binary, true), 7400);
        for end in (0..bytes.len()).step_by(97) {
            let _ = super::frames(&bytes[..end]);
        }
        let text = ascii(&scene(&joints, &frames, Format::Ascii, false));
        for end in (0..text.len()).step_by(211) {
            let _ = super::frames(&text.as_bytes()[..end]);
        }
        let mut old = BINARY_MAGIC.to_vec();
        old.extend_from_slice(&[0x1a, 0x00]);
        old.extend_from_slice(&6100u32.to_le_bytes());
        assert!(super::frames(&old).unwrap_err().contains("FBX 6.1"));
        assert!(super::frames(b"not an fbx file").is_err());
        // A skeleton without animation is no dance.
        let mut still = scene(&joints, &frames, Format::Binary, false);
        still[2].children.retain(|object| object.name == "Model");
        assert!(super::frames(&binary(&still, 7400)).unwrap_err().contains("animation"));
    }

    /// Compares an FBX motion with the BVH motion it was made from, by Blender for example:
    /// `FOSSY_BVH=dance.bvh FOSSY_FBX=dance.fbx cargo test --lib matches_a_bvh_file -- --ignored
    /// --nocapture`. The hips, spine and limbs must match. The neck, head and feet may not: they
    /// keep whatever pose each file rests in, and Blender writes the pose it was showing.
    #[test]
    #[ignore]
    fn matches_a_bvh_file() {
        let (Ok(bvh), Ok(fbx)) = (std::env::var("FOSSY_BVH"), std::env::var("FOSSY_FBX")) else {
            panic!("Set FOSSY_BVH and FOSSY_FBX");
        };
        let expected = crate::vrm::bvh::frames(&std::fs::read(bvh).unwrap()).unwrap();
        let got = super::frames(&std::fs::read(fbx).unwrap()).unwrap();
        eprintln!("{} and {} frames", expected.len(), got.len());
        let mut worst = vec![0.0f32; Bone::ALL.len()];
        for (a, b) in expected.iter().zip(&got) {
            for &bone in Bone::ALL {
                let angle = a.rotations[bone.index()].angle_between(b.rotations[bone.index()]);
                worst[bone.index()] = worst[bone.index()].max(angle);
            }
        }
        // Where the hips rest differs between the files, so compare how they move.
        let count = expected.len().min(got.len());
        let offset = (0..count).map(|index| got[index].hips - expected[index].hips).sum::<Vec3>() / count as f32;
        let hips = (0..count).map(|index| (got[index].hips - offset).distance(expected[index].hips)).fold(0.0, f32::max);
        for &bone in Bone::ALL {
            if worst[bone.index()] > 1e-4 {
                eprintln!("{bone:?}: at most {:.2}°", worst[bone.index()].to_degrees());
            }
        }
        eprintln!("hips: at most {hips:.4} leg lengths apart");
        let resting_differently = [Bone::Neck, Bone::Head, Bone::LeftFoot, Bone::RightFoot, Bone::LeftToes, Bone::RightToes];
        for &bone in Bone::ALL.iter().filter(|bone| !resting_differently.contains(bone)) {
            assert!(worst[bone.index()].to_degrees() < 1.0, "{bone:?}");
        }
        assert!(hips < 0.01);
    }

    /// Samples the FBX motions in `assets/mmd/motions/` (see `scripts/fetch-assets.sh`), which
    /// should stand on their feet and face the front.
    #[test]
    fn samples_the_sample_motions() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/mmd/motions");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            eprintln!("No motions in {}; skipped", dir.display());
            return;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if !path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("fbx")) {
                continue;
            }
            let frames = super::frames(&std::fs::read(&path).unwrap()).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            let count = frames.len() as f32;
            let height = frames.iter().map(|frame| frame.hips.y).sum::<f32>() / count;
            let down = frames
                .iter()
                .map(|frame| (pointing(frame, Bone::LeftUpperLeg, Vec3::NEG_Y).y + pointing(frame, Bone::RightUpperLeg, Vec3::NEG_Y).y) / 2.0)
                .sum::<f32>()
                / count;
            let ahead: Vec3 = frames.iter().map(|frame| frame.rotations[Bone::Hips.index()] * Vec3::Z).sum();
            eprintln!(
                "{}: {} frames, hips {height:+.2} leg lengths, thighs {down:.2} down, facing {:.2}",
                path.display(),
                frames.len(),
                ahead.normalize().z
            );
            assert!(height.abs() < 0.25, "the hips float or sink");
            assert!(down < -0.6, "the legs do not hang down");
        }
    }
}
