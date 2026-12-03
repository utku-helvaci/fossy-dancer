//! Node constraints (VRM 1.0's `VRMC_node_constraint`): helper bones that follow the humanoid
//! bones, such as twist bones in the arms and sleeves that point at the elbow. Evaluated as the
//! specification describes, after the pose and before the spring bones.

use super::model::{parent_world, update_subtree, Model, Node};
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// Copies the source's rotation about this axis of the destination (twist bones).
    Roll(Vec3),
    /// Turns this axis of the destination towards the source (sleeves).
    Aim(Vec3),
    /// Copies the source's rotation.
    Rotation,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Constraint {
    pub node: usize,
    pub source: usize,
    pub weight: f32,
    pub kind: Kind,
}

/// Reads the constraint of every node that has one, parents first.
pub fn read(json_nodes: &[Value], nodes: &[Node]) -> Vec<Constraint> {
    let mut constraints: Vec<Constraint> = json_nodes
        .iter()
        .enumerate()
        .filter_map(|(node, json)| parse(node, json.pointer("/extensions/VRMC_node_constraint/constraint")?, nodes.len()))
        .collect();
    constraints.sort_by_key(|constraint| {
        let mut depth = 0;
        let mut node = constraint.node;
        while let Some(parent) = nodes[node].parent {
            node = parent;
            depth += 1;
            if depth > nodes.len() {
                break;
            }
        }
        depth
    });
    constraints
}

fn parse(node: usize, constraint: &Value, node_count: usize) -> Option<Constraint> {
    let (name, settings) = constraint.as_object()?.iter().next()?;
    let source = settings["source"].as_u64()? as usize;
    if source == node || source >= node_count {
        return None;
    }
    let kind = match name.as_str() {
        "roll" => Kind::Roll(match settings["rollAxis"].as_str()? {
            "X" => Vec3::X,
            "Y" => Vec3::Y,
            "Z" => Vec3::Z,
            _ => return None,
        }),
        "aim" => Kind::Aim(match settings["aimAxis"].as_str()? {
            "PositiveX" => Vec3::X,
            "NegativeX" => Vec3::NEG_X,
            "PositiveY" => Vec3::Y,
            "NegativeY" => Vec3::NEG_Y,
            "PositiveZ" => Vec3::Z,
            "NegativeZ" => Vec3::NEG_Z,
            _ => return None,
        }),
        "rotation" => Kind::Rotation,
        _ => return None,
    };
    Some(Constraint {
        node,
        source,
        weight: settings["weight"].as_f64().unwrap_or(1.0).clamp(0.0, 1.0) as f32,
        kind,
    })
}

/// Rotates every constrained node in `locals` (translation, rotation, scale) and keeps `world`
/// up to date.
pub fn apply(model: &Model, locals: &mut [(Vec3, Quat, Vec3)], world: &mut [Mat4]) {
    for constraint in &model.constraints {
        let rest = model.nodes[constraint.node].rotation;
        let source_rest = model.nodes[constraint.source].rotation;
        let source_delta = source_rest.inverse() * locals[constraint.source].1;
        let target = match constraint.kind {
            Kind::Roll(axis) => {
                let in_parent = source_rest * source_delta * source_rest.inverse();
                let in_destination = rest.inverse() * in_parent * rest;
                let to = (in_destination * axis).try_normalize().unwrap_or(axis);
                rest * Quat::from_rotation_arc(axis, to).inverse() * in_destination
            }
            Kind::Aim(axis) => {
                let parent = parent_world(model, world, constraint.node);
                let parent_rotation = parent.to_scale_rotation_translation().1;
                let position = parent.transform_point3(locals[constraint.node].0);
                let from = ((parent_rotation * rest) * axis).normalize();
                let Some(to) = (world[constraint.source].w_axis.truncate() - position).try_normalize() else {
                    continue;
                };
                parent_rotation.inverse() * Quat::from_rotation_arc(from, to) * parent_rotation * rest
            }
            Kind::Rotation => rest * source_delta,
        };
        locals[constraint.node].1 = rest.slerp(target.normalize(), constraint.weight).normalize();
        update_subtree(model, locals, world, constraint.node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_each_kind_and_rejects_bad_sources() {
        let parse = |value: Value| parse(1, &value, 4);
        assert_eq!(
            parse(json!({"aim": {"source": 2, "aimAxis": "NegativeX"}})),
            Some(Constraint { node: 1, source: 2, weight: 1.0, kind: Kind::Aim(Vec3::NEG_X) })
        );
        assert_eq!(
            parse(json!({"roll": {"source": 0, "rollAxis": "Y", "weight": 0.5}})).map(|c| c.kind),
            Some(Kind::Roll(Vec3::Y))
        );
        assert_eq!(parse(json!({"rotation": {"source": 3}})).map(|c| c.kind), Some(Kind::Rotation));
        assert_eq!(parse(json!({"aim": {"source": 1, "aimAxis": "PositiveX"}})), None);
        assert_eq!(parse(json!({"aim": {"source": 9, "aimAxis": "PositiveX"}})), None);
        assert_eq!(parse(json!({"spin": {"source": 2}})), None);
    }
}
