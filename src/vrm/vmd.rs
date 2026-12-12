//! Reading MikuMikuDance motions (VMD): keyframes for bones and morphs at 30 frames per second,
//! with Bézier easing between them, plus when the leg IK is on. Written from the publicly
//! documented file layout.

use super::mmd::normalize_name;
use super::mmd_format::Reader;
use glam::{Quat, Vec3};
use std::collections::HashMap;

/// VMD frames per second.
pub const FPS: f32 = 30.0;
/// Motions longer than this are cut, in frames: ten minutes.
const MAX_FRAMES: u32 = 30 * 60 * 10;

/// One keyframe of a bone, in MMD's coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoneKey {
    pub frame: u32,
    pub translation: Vec3,
    pub rotation: Quat,
    /// Easing curves into this key from the one before, for X, Y, Z and the rotation: the two
    /// Bézier control points (x1, y1, x2, y2), each 0 to 127.
    pub curves: [[u8; 4]; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MorphKey {
    pub frame: u32,
    pub weight: f32,
}

/// A motion as the file describes it. Bone and morph names are in half-width letters.
#[derive(Debug, Clone, Default)]
pub struct Vmd {
    pub bones: HashMap<String, Vec<BoneKey>>,
    pub morphs: HashMap<String, Vec<MorphKey>>,
    /// From which frame each IK is on or off, by IK bone name.
    pub ik: HashMap<String, Vec<(u32, bool)>>,
}

impl Vmd {
    pub fn parse(bytes: &[u8]) -> Result<Vmd, String> {
        let mut reader = Reader::new(bytes);
        let header = reader.bytes(30)?;
        let name_length = if header.starts_with(b"Vocaloid Motion Data 0002") {
            20
        } else if header.starts_with(b"Vocaloid Motion Data file") {
            10
        } else {
            return Err(String::from("This is not a VMD motion"));
        };
        reader.skip(name_length)?;

        let mut vmd = Vmd::default();
        let bone_count = reader.u32()? as usize;
        for _ in 0..reader.count(bone_count, 111)? {
            let name = normalize_name(&reader.shift_jis(15)?);
            let frame = reader.u32()?;
            let translation = reader.vec3()?;
            let rotation = Quat::from_xyzw(reader.f32()?, reader.f32()?, reader.f32()?, reader.f32()?);
            let curve_bytes = reader.bytes(64)?;
            let curves = std::array::from_fn(|channel| std::array::from_fn(|point| curve_bytes[channel + 4 * point].min(127)));
            if frame > MAX_FRAMES {
                continue;
            }
            let rotation = if rotation.length_squared() > 1e-6 {
                rotation.normalize()
            } else {
                Quat::IDENTITY
            };
            vmd.bones.entry(name).or_default().push(BoneKey {
                frame,
                translation,
                rotation,
                curves,
            });
        }

        // The rest is optional: older files end after the bones or the morphs.
        if reader.remaining() >= 4 {
            let morph_count = reader.u32()? as usize;
            for _ in 0..reader.count(morph_count, 23)? {
                let name = normalize_name(&reader.shift_jis(15)?);
                let frame = reader.u32()?;
                let weight = reader.f32()?;
                if frame <= MAX_FRAMES {
                    vmd.morphs.entry(name).or_default().push(MorphKey { frame, weight });
                }
            }
        }
        let _ = read_ik(&mut reader, &mut vmd);

        for keys in vmd.bones.values_mut() {
            keys.sort_by_key(|key| key.frame);
            keys.dedup_by_key(|key| key.frame);
        }
        for keys in vmd.morphs.values_mut() {
            keys.sort_by_key(|key| key.frame);
            keys.dedup_by_key(|key| key.frame);
        }
        for switches in vmd.ik.values_mut() {
            switches.sort_by_key(|&(frame, _)| frame);
        }
        Ok(vmd)
    }

    /// The last frame with a key.
    pub fn last_frame(&self) -> u32 {
        let bones = self.bones.values().filter_map(|keys| keys.last()).map(|key| key.frame);
        let morphs = self.morphs.values().filter_map(|keys| keys.last()).map(|key| key.frame);
        bones.chain(morphs).max().unwrap_or(0)
    }

    /// A bone's translation and rotation at `frame` (MMD's coordinates), if it has keys.
    pub fn bone(&self, name: &str, frame: f32) -> Option<(Vec3, Quat)> {
        let keys = self.bones.get(name)?;
        let next = keys.partition_point(|key| (key.frame as f32) <= frame);
        Some(match (next.checked_sub(1).map(|i| &keys[i]), keys.get(next)) {
            (Some(before), Some(after)) => {
                let span = (after.frame - before.frame).max(1) as f32;
                let t = ((frame - before.frame as f32) / span).clamp(0.0, 1.0);
                let ease = |channel: usize| bezier(after.curves[channel], t);
                let translation = Vec3::new(
                    before.translation.x + (after.translation.x - before.translation.x) * ease(0),
                    before.translation.y + (after.translation.y - before.translation.y) * ease(1),
                    before.translation.z + (after.translation.z - before.translation.z) * ease(2),
                );
                (translation, before.rotation.slerp(after.rotation, ease(3)))
            }
            (Some(only), None) | (None, Some(only)) => (only.translation, only.rotation),
            (None, None) => return None,
        })
    }

    /// A morph's weight at `frame`, eased linearly between keys.
    pub fn morph(&self, name: &str, frame: f32) -> f32 {
        let Some(keys) = self.morphs.get(name) else {
            return 0.0;
        };
        let next = keys.partition_point(|key| (key.frame as f32) <= frame);
        match (next.checked_sub(1).map(|i| &keys[i]), keys.get(next)) {
            (Some(before), Some(after)) => {
                let span = (after.frame - before.frame).max(1) as f32;
                let t = ((frame - before.frame as f32) / span).clamp(0.0, 1.0);
                before.weight + (after.weight - before.weight) * t
            }
            (Some(only), None) | (None, Some(only)) => only.weight,
            (None, None) => 0.0,
        }
    }

    /// Whether the IK named `name` is on at `frame`. It is unless the motion turns it off.
    pub fn ik_on(&self, name: &str, frame: f32) -> bool {
        let Some(switches) = self.ik.get(name) else {
            return true;
        };
        let next = switches.partition_point(|&(at, _)| (at as f32) <= frame);
        next.checked_sub(1).map_or(true, |i| switches[i].1)
    }
}

fn read_ik(reader: &mut Reader, vmd: &mut Vmd) -> Result<(), String> {
    // Cameras, lights and shadows come first.
    let cameras = reader.u32()? as usize;
    reader.skip(61 * reader.count(cameras, 61)?)?;
    let lights = reader.u32()? as usize;
    reader.skip(28 * reader.count(lights, 28)?)?;
    let shadows = reader.u32()? as usize;
    reader.skip(9 * reader.count(shadows, 9)?)?;
    let frames = reader.u32()? as usize;
    for _ in 0..reader.count(frames, 9)? {
        let frame = reader.u32()?;
        let _shown = reader.u8()?;
        let count = reader.u32()? as usize;
        for _ in 0..reader.count(count, 21)? {
            let name = normalize_name(&reader.shift_jis(20)?);
            let on = reader.u8()? != 0;
            vmd.ik.entry(name).or_default().push((frame, on));
        }
    }
    Ok(())
}

/// MMD's easing: a cubic Bézier curve from (0, 0) to (1, 1) with control points scaled from
/// 0..127, read at `x` (the share of time passed) for the share of the change made.
pub fn bezier([x1, y1, x2, y2]: [u8; 4], x: f32) -> f32 {
    if x1 == y1 && x2 == y2 {
        return x;
    }
    let [x1, y1, x2, y2] = [x1, y1, x2, y2].map(|value| f32::from(value) / 127.0);
    let curve = |a: f32, b: f32, s: f32| {
        let inverse = 1.0 - s;
        3.0 * inverse * inverse * s * a + 3.0 * inverse * s * s * b + s * s * s
    };
    // x(s) rises from 0 to 1, so halving finds the s with x(s) = x.
    let (mut low, mut high) = (0.0f32, 1.0f32);
    for _ in 0..20 {
        let middle = 0.5 * (low + high);
        if curve(x1, x2, middle) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    curve(y1, y2, 0.5 * (low + high))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// "センター" and "まばたき" in Shift-JIS.
    const CENTER: &[u8] = &[0x83, 0x5A, 0x83, 0x93, 0x83, 0x5E, 0x81, 0x5B];
    const BLINK: &[u8] = &[0x82, 0xDC, 0x82, 0xCE, 0x82, 0xBD, 0x82, 0xAB];

    fn name(bytes: &[u8], length: usize) -> Vec<u8> {
        let mut out = bytes.to_vec();
        out.resize(length, 0);
        out
    }

    /// A motion with two keys for the center bone, ten frames apart, with linear easing, and a
    /// blink.
    pub fn tiny_vmd() -> Vec<u8> {
        let mut out = name(b"Vocaloid Motion Data 0002", 30);
        out.extend(name(b"model", 20));
        out.extend_from_slice(&2u32.to_le_bytes());
        for (frame, y, turn) in [(0u32, 0.0f32, 0.0f32), (10, 2.0, std::f32::consts::FRAC_PI_2)] {
            out.extend(name(CENTER, 15));
            out.extend_from_slice(&frame.to_le_bytes());
            for value in [0.0, y, 0.0] {
                out.extend_from_slice(&value.to_le_bytes());
            }
            let rotation = Quat::from_rotation_y(turn);
            for value in rotation.to_array() {
                out.extend_from_slice(&value.to_le_bytes());
            }
            // Linear easing: control points on the diagonal.
            let mut curves = [0u8; 64];
            for channel in 0..4 {
                curves[channel] = 20;
                curves[channel + 4] = 20;
                curves[channel + 8] = 107;
                curves[channel + 12] = 107;
            }
            out.extend_from_slice(&curves);
        }
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend(name(BLINK, 15));
        out.extend_from_slice(&5u32.to_le_bytes());
        out.extend_from_slice(&1.0f32.to_le_bytes());
        out
    }

    #[test]
    fn reads_keys_and_eases_between_them() {
        let vmd = Vmd::parse(&tiny_vmd()).unwrap();
        assert_eq!(vmd.last_frame(), 10);
        let (translation, rotation) = vmd.bone("センター", 5.0).unwrap();
        assert!((translation.y - 1.0).abs() < 1e-3, "{translation}");
        let expected = Quat::from_rotation_y(std::f32::consts::FRAC_PI_4);
        assert!(rotation.angle_between(expected) < 1e-3);
        assert_eq!(vmd.bone("センター", 40.0).unwrap().0.y, 2.0);
        assert!(vmd.bone("頭", 0.0).is_none());
        assert_eq!(vmd.morph("まばたき", 3.0), 1.0);
        assert!(vmd.ik_on("左足IK", 0.0));
    }

    #[test]
    fn eases_like_mmd() {
        // The default curve is a straight line.
        assert!((bezier([20, 20, 107, 107], 0.3) - 0.3).abs() < 1e-6);
        // Ease in: slow at first.
        let slow = bezier([64, 0, 127, 127], 0.25);
        assert!(slow < 0.15, "{slow}");
        assert!((bezier([64, 0, 127, 127], 1.0) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn rejects_other_files() {
        assert!(Vmd::parse(b"PMX ").is_err());
        assert!(Vmd::parse(&[0; 10]).is_err());
    }
}
