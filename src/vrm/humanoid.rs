//! The humanoid bones a VRM model maps onto its nodes.

macro_rules! bones {
    ($($bone:ident => $name:literal,)*) => {
        /// A humanoid bone.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Bone {
            $($bone,)*
        }

        /// VRM 1.0 bone names, in [`Bone`] order.
        const NAMES: &[&str] = &[$($name,)*];

        impl Bone {
            pub const ALL: &'static [Bone] = &[$(Bone::$bone,)*];
        }
    };
}

bones! {
    Hips => "hips",
    Spine => "spine",
    Chest => "chest",
    UpperChest => "upperChest",
    Neck => "neck",
    Head => "head",
    LeftEye => "leftEye",
    RightEye => "rightEye",
    Jaw => "jaw",
    LeftUpperLeg => "leftUpperLeg",
    LeftLowerLeg => "leftLowerLeg",
    LeftFoot => "leftFoot",
    LeftToes => "leftToes",
    RightUpperLeg => "rightUpperLeg",
    RightLowerLeg => "rightLowerLeg",
    RightFoot => "rightFoot",
    RightToes => "rightToes",
    LeftShoulder => "leftShoulder",
    LeftUpperArm => "leftUpperArm",
    LeftLowerArm => "leftLowerArm",
    LeftHand => "leftHand",
    RightShoulder => "rightShoulder",
    RightUpperArm => "rightUpperArm",
    RightLowerArm => "rightLowerArm",
    RightHand => "rightHand",
    LeftThumbMetacarpal => "leftThumbMetacarpal",
    LeftThumbProximal => "leftThumbProximal",
    LeftThumbDistal => "leftThumbDistal",
    LeftIndexProximal => "leftIndexProximal",
    LeftIndexIntermediate => "leftIndexIntermediate",
    LeftIndexDistal => "leftIndexDistal",
    LeftMiddleProximal => "leftMiddleProximal",
    LeftMiddleIntermediate => "leftMiddleIntermediate",
    LeftMiddleDistal => "leftMiddleDistal",
    LeftRingProximal => "leftRingProximal",
    LeftRingIntermediate => "leftRingIntermediate",
    LeftRingDistal => "leftRingDistal",
    LeftLittleProximal => "leftLittleProximal",
    LeftLittleIntermediate => "leftLittleIntermediate",
    LeftLittleDistal => "leftLittleDistal",
    RightThumbMetacarpal => "rightThumbMetacarpal",
    RightThumbProximal => "rightThumbProximal",
    RightThumbDistal => "rightThumbDistal",
    RightIndexProximal => "rightIndexProximal",
    RightIndexIntermediate => "rightIndexIntermediate",
    RightIndexDistal => "rightIndexDistal",
    RightMiddleProximal => "rightMiddleProximal",
    RightMiddleIntermediate => "rightMiddleIntermediate",
    RightMiddleDistal => "rightMiddleDistal",
    RightRingProximal => "rightRingProximal",
    RightRingIntermediate => "rightRingIntermediate",
    RightRingDistal => "rightRingDistal",
    RightLittleProximal => "rightLittleProximal",
    RightLittleIntermediate => "rightLittleIntermediate",
    RightLittleDistal => "rightLittleDistal",
}

pub const BONE_COUNT: usize = NAMES.len();

/// Bones every VRM model has, and that the dances need.
pub const REQUIRED: [Bone; 15] = [
    Bone::Hips,
    Bone::Spine,
    Bone::Head,
    Bone::LeftUpperArm,
    Bone::LeftLowerArm,
    Bone::LeftHand,
    Bone::RightUpperArm,
    Bone::RightLowerArm,
    Bone::RightHand,
    Bone::LeftUpperLeg,
    Bone::LeftLowerLeg,
    Bone::LeftFoot,
    Bone::RightUpperLeg,
    Bone::RightLowerLeg,
    Bone::RightFoot,
];

/// The four-finger bones of each hand, from the knuckle out. Used to curl the fingers.
pub const LEFT_FINGERS: [Bone; 12] = [
    Bone::LeftIndexProximal,
    Bone::LeftIndexIntermediate,
    Bone::LeftIndexDistal,
    Bone::LeftMiddleProximal,
    Bone::LeftMiddleIntermediate,
    Bone::LeftMiddleDistal,
    Bone::LeftRingProximal,
    Bone::LeftRingIntermediate,
    Bone::LeftRingDistal,
    Bone::LeftLittleProximal,
    Bone::LeftLittleIntermediate,
    Bone::LeftLittleDistal,
];
pub const RIGHT_FINGERS: [Bone; 12] = [
    Bone::RightIndexProximal,
    Bone::RightIndexIntermediate,
    Bone::RightIndexDistal,
    Bone::RightMiddleProximal,
    Bone::RightMiddleIntermediate,
    Bone::RightMiddleDistal,
    Bone::RightRingProximal,
    Bone::RightRingIntermediate,
    Bone::RightRingDistal,
    Bone::RightLittleProximal,
    Bone::RightLittleIntermediate,
    Bone::RightLittleDistal,
];

impl Bone {
    pub fn index(self) -> usize {
        self as usize
    }

    /// The bone with this VRM 1.0 name, or this VRM 0.x name when `vrm0` is set. VRM 0.x calls
    /// the thumb bones proximal, intermediate and distal; VRM 1.0 calls them metacarpal,
    /// proximal and distal.
    pub fn from_name(name: &str, vrm0: bool) -> Option<Bone> {
        let name = if vrm0 {
            match name {
                "leftThumbProximal" => "leftThumbMetacarpal",
                "leftThumbIntermediate" => "leftThumbProximal",
                "rightThumbProximal" => "rightThumbMetacarpal",
                "rightThumbIntermediate" => "rightThumbProximal",
                other => other,
            }
        } else {
            name
        };
        NAMES
            .iter()
            .position(|&known| known == name)
            .map(|index| Bone::ALL[index])
    }
}

/// Which node each humanoid bone is.
#[derive(Debug, Clone)]
pub struct Humanoid {
    nodes: [Option<usize>; BONE_COUNT],
}

impl Default for Humanoid {
    fn default() -> Self {
        Self {
            nodes: [None; BONE_COUNT],
        }
    }
}

impl Humanoid {
    pub fn node(&self, bone: Bone) -> Option<usize> {
        self.nodes[bone.index()]
    }

    pub fn set(&mut self, bone: Bone, node: usize) {
        self.nodes[bone.index()] = Some(node);
    }

    pub fn missing_required(&self) -> Vec<Bone> {
        REQUIRED
            .into_iter()
            .filter(|&bone| self.node(bone).is_none())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_vrm0_thumbs_are_renamed() {
        assert_eq!(Bone::ALL.len(), BONE_COUNT);
        for &bone in Bone::ALL {
            assert_eq!(Bone::from_name(NAMES[bone.index()], false), Some(bone));
        }
        assert_eq!(Bone::from_name("leftThumbIntermediate", true), Some(Bone::LeftThumbProximal));
        assert_eq!(Bone::from_name("leftThumbProximal", true), Some(Bone::LeftThumbMetacarpal));
        assert_eq!(Bone::from_name("leftThumbProximal", false), Some(Bone::LeftThumbProximal));
        assert_eq!(Bone::from_name("tail", false), None);
    }
}
