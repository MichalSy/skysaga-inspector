//! Die freie Farbwahl gilt nur für die unbestimmten Kanäle dieser Szene.
const GREEN: &str = "Plant_Green";
const LIME: &str = "Plant_Lime";
const BARK: &str = "Wood_Brown";
const RED: &str = "Fabric_Red";
const WHITE: &str = "Fabric_White";
const BLUE: &str = "Fabric_Blue";
const SKIN: &str = "Human_Skin_Light";
const HAIR: &str = "Human_Hair_Brown";
const BONE: &str = "Bone_White";
const WOLF: &str = "Wolf_Skin_Brown";

pub(super) fn selected(name: &str) -> Option<[&'static str; 4]> {
    match name {
        "Light_Lantern_A" => Some(["", "Wax_Yellow", "", ""]),
        "Flag_A" => Some([RED, "", "", ""]),
        "Tent" => Some([WHITE, BLUE, BLUE, "Fabric_Brown"]),
        "Shrub_CottonPlant_A" => Some(["Plant_Brown", "Plant_Brown", WHITE, ""]),
        "Shrub_A" | "Shrub_B" => Some([GREEN, "Plant_Red", "", ""]),
        "Mushroom_Field_A" | "Mushroom_Field_B" => Some(["Plant_White", "Plant_Brown", "", ""]),
        n if n.starts_with("Scatter_Grass") => Some([LIME; 4]),
        n if n.starts_with("Scatter_Flower") => {
            Some([GREEN, "Plant_Red", "Plant_White", "Plant_Yellow"])
        }
        n if n.starts_with("Scatter_Leaves") => Some([GREEN; 4]),
        n if n.starts_with("o_char_HumanHair") => Some([HAIR; 4]),
        n if n.starts_with("o_char_Human") => Some([SKIN, HAIR, "", SKIN]),
        n if n.starts_with("o_crea_Skeleton") => Some([BONE, BONE, "Skeleton_Eyes_Green", BONE]),
        n if n.contains("wolf") => Some([WOLF, WOLF, "Wolf_Eyes_Brown", WOLF]),
        n if n.starts_with("o_gear_explorer") => {
            Some([BLUE, "Fabric_Brown", "metal_Yellow", WHITE])
        }
        n if n.starts_with("o_gear_settler") => Some([RED, BARK, WHITE, RED]),
        _ => None,
    }
}
