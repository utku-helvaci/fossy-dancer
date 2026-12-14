//! Materials: glTF's own, VRM 1.0's MToon extension and VRM 0.x's material properties, all
//! turned into one toon shading description.
//!
//! The shading follows the public MToon specification: a lit and a shade color mixed by how much
//! a surface faces the light, plus ambient light, rim light, matcap, emission and outlines.

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlphaMode {
    Opaque,
    Mask,
    Blend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlineMode {
    None,
    /// Width in meters.
    World,
    /// Width as a fraction of the screen height.
    Screen,
}

/// A texture used by a material: an index into the model's glTF textures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureSlot {
    pub texture: usize,
}

#[derive(Debug, Clone)]
pub struct Material {
    /// Linear RGB and alpha.
    pub base_color: [f32; 4],
    pub base_texture: Option<TextureSlot>,
    /// Offset (x, y) and scale (x, y) applied to the UVs of every texture.
    pub uv_transform: [f32; 4],
    pub alpha_mode: AlphaMode,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    /// Draws the base color as is, without lighting.
    pub unlit: bool,

    pub shade_color: [f32; 3],
    pub shade_texture: Option<TextureSlot>,
    /// The range of `dot(normal, light)` over which shading goes from the shade color to the lit
    /// color.
    pub shade_range: [f32; 2],
    pub shade_shift_texture: Option<(TextureSlot, f32)>,
    /// How much ambient light ignores the surface's direction (0 = follows it, 1 = uniform).
    pub gi_equalization: f32,

    pub emissive: [f32; 3],
    pub emissive_texture: Option<TextureSlot>,

    pub rim_color: [f32; 3],
    pub rim_fresnel_power: f32,
    pub rim_lift: f32,
    pub rim_lighting_mix: f32,
    pub rim_texture: Option<TextureSlot>,
    pub matcap_color: [f32; 3],
    pub matcap_texture: Option<TextureSlot>,

    pub outline_mode: OutlineMode,
    pub outline_width: f32,
    pub outline_width_texture: Option<TextureSlot>,
    pub outline_color: [f32; 3],
    pub outline_lighting_mix: f32,

    /// Transparent materials are drawn in this order, lowest first.
    pub render_order: i32,
    /// Whether a transparent material writes depth.
    pub z_write: bool,
    /// A light strip on a podium, which shines in the color of the chords heard.
    pub glow: bool,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            base_texture: None,
            uv_transform: [0.0, 0.0, 1.0, 1.0],
            alpha_mode: AlphaMode::Opaque,
            alpha_cutoff: 0.5,
            double_sided: false,
            unlit: false,
            shade_color: [0.6; 3],
            shade_texture: None,
            shade_range: [-0.4, 0.6],
            shade_shift_texture: None,
            gi_equalization: 0.9,
            emissive: [0.0; 3],
            emissive_texture: None,
            rim_color: [0.0; 3],
            rim_fresnel_power: 5.0,
            rim_lift: 0.0,
            rim_lighting_mix: 1.0,
            rim_texture: None,
            matcap_color: [1.0; 3],
            matcap_texture: None,
            outline_mode: OutlineMode::None,
            outline_width: 0.0,
            outline_width_texture: None,
            outline_color: [0.0; 3],
            outline_lighting_mix: 1.0,
            render_order: 0,
            z_write: false,
            glow: false,
        }
    }
}

impl Material {
    /// Reads a glTF material, using its VRM 1.0 MToon extension if it has one. `vrm0` is the
    /// matching entry of a VRM 0.x model's `materialProperties`, which overrides the rest.
    pub fn parse(json: &Value, vrm0: Option<&Value>) -> Self {
        let mut material = Self::from_gltf(json);
        if let Some(mtoon) = json.pointer("/extensions/VRMC_materials_mtoon") {
            material.apply_mtoon1(mtoon);
        }
        if let Some(properties) = vrm0 {
            material.apply_vrm0(properties);
        }
        material
    }

    /// Whether a material is a light strip: it glows by itself, and its name says it is a light
    /// ("LED", "Light strip", "glow", "neon").
    pub fn is_light_strip(&self, name: &str) -> bool {
        let glows = self.emissive.iter().any(|&channel| channel > 0.0) || self.emissive_texture.is_some();
        let lower = name.to_lowercase();
        let named = lower
            .split(|character: char| !character.is_alphanumeric())
            .any(|word| matches!(word, "led" | "leds" | "light" | "lights" | "glow" | "neon" | "strip"));
        glows && named
    }

    fn from_gltf(json: &Value) -> Self {
        let pbr = &json["pbrMetallicRoughness"];
        let base_color = color4(&pbr["baseColorFactor"]).unwrap_or([1.0; 4]);
        let base_texture = texture(&pbr["baseColorTexture"]);
        let uv_transform = pbr
            .pointer("/baseColorTexture/extensions/KHR_texture_transform")
            .map(|transform| {
                let offset = vec2(&transform["offset"]).unwrap_or([0.0, 0.0]);
                let scale = vec2(&transform["scale"]).unwrap_or([1.0, 1.0]);
                [offset[0], offset[1], scale[0], scale[1]]
            })
            .unwrap_or([0.0, 0.0, 1.0, 1.0]);

        let emissive_strength = json
            .pointer("/extensions/KHR_materials_emissive_strength/emissiveStrength")
            .and_then(Value::as_f64)
            .unwrap_or(1.0) as f32;
        let emissive = color3(&json["emissiveFactor"])
            .unwrap_or([0.0; 3])
            .map(|channel| channel * emissive_strength);

        let alpha_mode = match json["alphaMode"].as_str() {
            Some("MASK") => AlphaMode::Mask,
            Some("BLEND") => AlphaMode::Blend,
            _ => AlphaMode::Opaque,
        };
        let unlit = json.pointer("/extensions/KHR_materials_unlit").is_some();

        // Plain PBR materials get a soft two-tone look so they sit well next to toon materials.
        let [r, g, b, _] = base_color;
        Self {
            base_color,
            base_texture,
            uv_transform,
            alpha_mode,
            alpha_cutoff: number(&json["alphaCutoff"]).unwrap_or(0.5),
            double_sided: json["doubleSided"].as_bool().unwrap_or(false),
            unlit,
            shade_color: [r * 0.55, g * 0.55, b * 0.6],
            shade_texture: base_texture,
            emissive,
            emissive_texture: texture(&json["emissiveTexture"]),
            ..Self::default()
        }
    }

    fn apply_mtoon1(&mut self, mtoon: &Value) {
        self.unlit = false;
        self.shade_color = color3(&mtoon["shadeColorFactor"]).unwrap_or([0.0; 3]);
        self.shade_texture = texture(&mtoon["shadeMultiplyTexture"]);
        let shift = number(&mtoon["shadingShiftFactor"]).unwrap_or(0.0);
        let toony = number(&mtoon["shadingToonyFactor"]).unwrap_or(0.9);
        // linearstep(-1 + toony, 1 - toony, NdotL + shift), as a range of NdotL alone.
        self.shade_range = [-1.0 + toony - shift, 1.0 - toony - shift];
        self.shade_shift_texture = texture(&mtoon["shadingShiftTexture"]).map(|slot| {
            let scale = number(&mtoon["shadingShiftTexture"]["scale"]).unwrap_or(1.0);
            (slot, scale)
        });
        self.gi_equalization = number(&mtoon["giEqualizationFactor"]).unwrap_or(0.9);

        self.matcap_color = color3(&mtoon["matcapFactor"]).unwrap_or([1.0; 3]);
        self.matcap_texture = texture(&mtoon["matcapTexture"]);
        self.rim_color = color3(&mtoon["parametricRimColorFactor"]).unwrap_or([0.0; 3]);
        self.rim_fresnel_power = number(&mtoon["parametricRimFresnelPowerFactor"]).unwrap_or(5.0);
        self.rim_lift = number(&mtoon["parametricRimLiftFactor"]).unwrap_or(0.0);
        self.rim_texture = texture(&mtoon["rimMultiplyTexture"]);
        self.rim_lighting_mix = number(&mtoon["rimLightingMixFactor"]).unwrap_or(1.0);

        self.outline_mode = match mtoon["outlineWidthMode"].as_str() {
            Some("worldCoordinates") => OutlineMode::World,
            Some("screenCoordinates") => OutlineMode::Screen,
            _ => OutlineMode::None,
        };
        self.outline_width = number(&mtoon["outlineWidthFactor"]).unwrap_or(0.0);
        self.outline_width_texture = texture(&mtoon["outlineWidthMultiplyTexture"]);
        self.outline_color = color3(&mtoon["outlineColorFactor"]).unwrap_or([0.0; 3]);
        self.outline_lighting_mix = number(&mtoon["outlineLightingMixFactor"]).unwrap_or(1.0);

        self.z_write = mtoon["transparentWithZWrite"].as_bool().unwrap_or(false);
        self.render_order = mtoon["renderQueueOffsetNumber"].as_i64().unwrap_or(0) as i32;
    }

    /// VRM 0.x stores Unity material properties. Its colors are sRGB-encoded.
    fn apply_vrm0(&mut self, properties: &Value) {
        let shader = properties["shader"].as_str().unwrap_or_default();
        let floats = &properties["floatProperties"];
        let vectors = &properties["vectorProperties"];
        let textures = &properties["textureProperties"];
        let float = |name: &str| number(&floats[name]);
        let srgb = |name: &str| vec4(&vectors[name]).map(srgb_to_linear);
        let tex = |name: &str| {
            textures[name]
                .as_u64()
                .map(|index| TextureSlot { texture: index as usize })
        };

        if let Some(queue) = properties["renderQueue"].as_i64() {
            self.render_order = queue as i32;
        }
        if let Some([x, y, sx, sy]) = vec4(&vectors["_MainTex"]) {
            self.uv_transform = [x, y, sx, sy];
        }

        match shader {
            "VRM/MToon" => {}
            "VRM/UnlitTexture" | "VRM/UnlitCutout" | "VRM/UnlitTransparent"
            | "VRM/UnlitTransparentZWrite" => {
                self.unlit = true;
                self.base_texture = tex("_MainTex").or(self.base_texture);
                self.alpha_mode = match shader {
                    "VRM/UnlitCutout" => AlphaMode::Mask,
                    "VRM/UnlitTransparent" | "VRM/UnlitTransparentZWrite" => AlphaMode::Blend,
                    _ => AlphaMode::Opaque,
                };
                self.z_write = shader == "VRM/UnlitTransparentZWrite";
                return;
            }
            // "VRM_USE_GLTFSHADER" and anything unknown: keep the glTF material.
            _ => return,
        }

        self.unlit = false;
        if let Some(color) = srgb("_Color") {
            self.base_color = color;
        }
        self.base_texture = tex("_MainTex");
        if let Some([r, g, b, _]) = srgb("_ShadeColor") {
            self.shade_color = [r, g, b];
        }
        self.shade_texture = tex("_ShadeTexture");
        let shift = float("_ShadeShift").unwrap_or(0.0);
        let toony = float("_ShadeToony").unwrap_or(0.9);
        // MToon 0.x maps NdotL from [shift, lerp(1, shift, toony)] to [0, 1].
        self.shade_range = [shift, 1.0 + (shift - 1.0) * toony];
        self.shade_shift_texture = None;
        self.gi_equalization = 1.0 - float("_IndirectLightIntensity").unwrap_or(0.1);

        if let Some([r, g, b, _]) = srgb("_EmissionColor") {
            self.emissive = [r, g, b];
        }
        self.emissive_texture = tex("_EmissionMap");
        if let Some([r, g, b, _]) = srgb("_RimColor") {
            self.rim_color = [r, g, b];
        }
        self.rim_fresnel_power = float("_RimFresnelPower").unwrap_or(1.0);
        self.rim_lift = float("_RimLift").unwrap_or(0.0);
        self.rim_lighting_mix = float("_RimLightingMix").unwrap_or(0.0);
        self.rim_texture = tex("_RimTexture");
        self.matcap_color = [1.0; 3];
        self.matcap_texture = tex("_SphereAdd");

        let width = float("_OutlineWidth").unwrap_or(0.0);
        (self.outline_mode, self.outline_width) = match float("_OutlineWidthMode").unwrap_or(0.0) as i32 {
            // Centimeters.
            1 => (OutlineMode::World, width * 0.01),
            // Percent of the screen height.
            2 => (OutlineMode::Screen, width * 0.01),
            _ => (OutlineMode::None, 0.0),
        };
        self.outline_width_texture = tex("_OutlineWidthTexture");
        if let Some([r, g, b, _]) = srgb("_OutlineColor") {
            self.outline_color = [r, g, b];
        }
        self.outline_lighting_mix = if float("_OutlineColorMode").unwrap_or(0.0) as i32 == 1 {
            float("_OutlineLightingMix").unwrap_or(1.0)
        } else {
            0.0
        };

        (self.alpha_mode, self.z_write) = match float("_BlendMode").unwrap_or(0.0) as i32 {
            1 => (AlphaMode::Mask, true),
            2 => (AlphaMode::Blend, false),
            3 => (AlphaMode::Blend, true),
            _ => (AlphaMode::Opaque, true),
        };
        self.alpha_cutoff = float("_Cutoff").unwrap_or(0.5);
        self.double_sided = float("_CullMode").unwrap_or(2.0) as i32 == 0;
    }

    /// Whether this material is drawn after the opaque ones.
    pub fn is_transparent(&self) -> bool {
        self.alpha_mode == AlphaMode::Blend
    }

    /// The textures this material samples, each with whether it holds sRGB-encoded color.
    pub fn textures(&self) -> impl Iterator<Item = (usize, bool)> + '_ {
        let color = [
            self.base_texture,
            self.shade_texture,
            self.emissive_texture,
            self.rim_texture,
            self.matcap_texture,
        ];
        let data = [
            self.shade_shift_texture.map(|(slot, _)| slot),
            self.outline_width_texture,
        ];
        color
            .into_iter()
            .flatten()
            .map(|slot| (slot.texture, true))
            .chain(data.into_iter().flatten().map(|slot| (slot.texture, false)))
    }
}

fn texture(info: &Value) -> Option<TextureSlot> {
    info["index"].as_u64().map(|index| TextureSlot {
        texture: index as usize,
    })
}

fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|number| number as f32).filter(|number| number.is_finite())
}

fn numbers<const N: usize>(value: &Value) -> Option<[f32; N]> {
    let array = value.as_array()?;
    if array.len() < N {
        return None;
    }
    let mut out = [0.0; N];
    for (slot, value) in out.iter_mut().zip(array) {
        *slot = number(value)?;
    }
    Some(out)
}

fn vec2(value: &Value) -> Option<[f32; 2]> {
    numbers(value)
}

fn color3(value: &Value) -> Option<[f32; 3]> {
    numbers(value)
}

fn color4(value: &Value) -> Option<[f32; 4]> {
    numbers(value)
}

fn vec4(value: &Value) -> Option<[f32; 4]> {
    numbers(value)
}

pub(super) fn srgb_to_linear([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    let decode = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    [decode(r), decode(g), decode(b), a]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mtoon1_shading_shift_and_toony_become_a_range() {
        let material = Material::parse(
            &json!({
                "pbrMetallicRoughness": {"baseColorFactor": [1, 0.5, 0.25, 1]},
                "extensions": {"VRMC_materials_mtoon": {
                    "shadingShiftFactor": 0.1, "shadingToonyFactor": 0.8,
                    "shadeColorFactor": [0.2, 0.1, 0.1],
                    "outlineWidthMode": "worldCoordinates", "outlineWidthFactor": 0.002
                }, "KHR_materials_unlit": {}}
            }),
            None,
        );
        assert!(!material.unlit);
        let [min, max] = material.shade_range;
        assert!((min - (-0.3)).abs() < 1e-6 && (max - 0.1).abs() < 1e-6);
        assert_eq!(material.outline_mode, OutlineMode::World);
        assert_eq!(material.shade_color, [0.2, 0.1, 0.1]);
    }

    #[test]
    fn vrm0_properties_override_the_gltf_material() {
        let material = Material::parse(
            &json!({"pbrMetallicRoughness": {"baseColorFactor": [0, 0, 0, 1]},
                    "extensions": {"KHR_materials_unlit": {}}}),
            Some(&json!({
                "shader": "VRM/MToon", "renderQueue": 3001,
                "floatProperties": {"_ShadeShift": -0.2, "_ShadeToony": 0.5, "_BlendMode": 3,
                                    "_OutlineWidthMode": 1, "_OutlineWidth": 0.2, "_CullMode": 0},
                "vectorProperties": {"_Color": [1, 1, 1, 0.5], "_ShadeColor": [0.5, 0.5, 0.5, 1]},
                "textureProperties": {"_MainTex": 3, "_SphereAdd": 1}
            })),
        );
        assert!(!material.unlit);
        assert_eq!(material.base_color, [1.0, 1.0, 1.0, 0.5]);
        assert!((material.shade_color[0] - 0.214).abs() < 1e-3);
        let [min, max] = material.shade_range;
        assert!((min + 0.2).abs() < 1e-6 && (max - 0.4).abs() < 1e-6);
        assert_eq!((material.alpha_mode, material.z_write), (AlphaMode::Blend, true));
        assert_eq!(material.render_order, 3001);
        assert!((material.outline_width - 0.002).abs() < 1e-6);
        assert!(material.double_sided);
        assert_eq!(material.base_texture, Some(TextureSlot { texture: 3 }));
        assert_eq!(material.matcap_texture, Some(TextureSlot { texture: 1 }));
    }
}
