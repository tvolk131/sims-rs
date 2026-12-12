//! `shape_geometry`: the boxes and colors each furniture shape is drawn from.

use super::*;

pub(super) fn shape_geometry(
    shape: FurnitureShape,
    primary: [u8; 3],
    accent: [u8; 3],
    trim: [u8; 3],
) -> Vec<IsoBox> {
    match shape {
        FurnitureShape::Bench => vec![
            // Four corner legs
            IsoBox {
                min: [-0.42, -0.22, 0.0],
                max: [-0.34, -0.14, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.34, -0.22, 0.0],
                max: [0.42, -0.14, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.42, 0.14, 0.0],
                max: [-0.34, 0.22, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.34, 0.14, 0.0],
                max: [0.42, 0.22, 0.28],
                base_rgb: trim,
            },
            // Bench seat plank
            IsoBox {
                min: [-0.45, -0.24, 0.28],
                max: [0.45, 0.24, 0.38],
                base_rgb: primary,
            },
            // Slatted backrest
            IsoBox {
                min: [-0.44, 0.16, 0.38],
                max: [0.44, 0.24, 0.72],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Cot => vec![
            // Frame legs
            IsoBox {
                min: [-0.44, -0.44, 0.0],
                max: [-0.36, -0.36, 0.22],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.36, -0.44, 0.0],
                max: [0.44, -0.36, 0.22],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.44, 0.36, 0.0],
                max: [-0.36, 0.44, 0.22],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.36, 0.36, 0.0],
                max: [0.44, 0.44, 0.22],
                base_rgb: trim,
            },
            // Cot canvas base
            IsoBox {
                min: [-0.44, -0.44, 0.22],
                max: [0.44, 0.44, 0.36],
                base_rgb: primary,
            },
            // Pillow & blanket fold
            IsoBox {
                min: [-0.36, 0.18, 0.36],
                max: [0.36, 0.40, 0.48],
                base_rgb: accent,
            },
            IsoBox {
                min: [-0.42, -0.42, 0.36],
                max: [0.42, 0.14, 0.42],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Basin => vec![
            // Ceramic pedestal
            IsoBox {
                min: [-0.20, -0.20, 0.0],
                max: [0.20, 0.20, 0.36],
                base_rgb: primary,
            },
            // Bowl rim
            IsoBox {
                min: [-0.32, -0.28, 0.36],
                max: [0.32, 0.28, 0.56],
                base_rgb: accent,
            },
            // Rear cistern / backsplash
            IsoBox {
                min: [-0.28, 0.14, 0.56],
                max: [0.28, 0.30, 0.92],
                base_rgb: primary,
            },
            // Metallic flush handle accent
            IsoBox {
                min: [-0.34, 0.18, 0.80],
                max: [-0.28, 0.24, 0.86],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Table => vec![
            IsoBox {
                min: [-0.40, -0.40, 0.0],
                max: [-0.32, -0.32, 0.55],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.32, -0.40, 0.0],
                max: [0.40, -0.32, 0.55],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.40, 0.32, 0.0],
                max: [-0.32, 0.40, 0.55],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.32, 0.32, 0.0],
                max: [0.40, 0.40, 0.55],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.45, -0.45, 0.55],
                max: [0.45, 0.45, 0.65],
                base_rgb: primary,
            },
        ],
        FurnitureShape::Chair => vec![
            IsoBox {
                min: [-0.26, -0.26, 0.0],
                max: [-0.18, -0.18, 0.30],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.18, -0.26, 0.0],
                max: [0.26, -0.18, 0.30],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.26, 0.18, 0.0],
                max: [-0.18, 0.26, 0.30],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.18, 0.18, 0.0],
                max: [0.26, 0.26, 0.30],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.28, -0.28, 0.30],
                max: [0.28, 0.28, 0.38],
                base_rgb: primary,
            },
            IsoBox {
                min: [-0.28, 0.20, 0.38],
                max: [0.28, 0.28, 0.78],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Box => vec![IsoBox {
            min: [-0.35, -0.35, 0.0],
            max: [0.35, 0.35, 0.60],
            base_rgb: primary,
        }],
        FurnitureShape::DoubleBed => vec![
            // Corner posts
            IsoBox {
                min: [-0.46, -0.46, 0.0],
                max: [-0.38, -0.38, 0.50],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.38, -0.46, 0.0],
                max: [0.46, -0.38, 0.50],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.46, 0.38, 0.0],
                max: [-0.38, 0.46, 0.86],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.38, 0.38, 0.0],
                max: [0.46, 0.46, 0.86],
                base_rgb: trim,
            },
            // Wooden base plinth & headboard
            IsoBox {
                min: [-0.46, -0.46, 0.14],
                max: [0.46, 0.46, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.44, 0.38, 0.28],
                max: [0.44, 0.46, 0.80],
                base_rgb: trim,
            },
            // Low footboard rail
            IsoBox {
                min: [-0.44, -0.46, 0.28],
                max: [0.44, -0.40, 0.44],
                base_rgb: trim,
            },
            // Mattress & quilted comforter
            IsoBox {
                min: [-0.42, -0.40, 0.28],
                max: [0.42, 0.38, 0.46],
                base_rgb: primary,
            },
            // Twin pillows
            IsoBox {
                min: [-0.36, 0.16, 0.46],
                max: [-0.04, 0.34, 0.56],
                base_rgb: accent,
            },
            IsoBox {
                min: [0.04, 0.16, 0.46],
                max: [0.36, 0.34, 0.56],
                base_rgb: accent,
            },
            // Folded runner blanket
            IsoBox {
                min: [-0.41, -0.38, 0.46],
                max: [0.41, -0.10, 0.51],
                base_rgb: accent,
            },
        ],
        // Left tile half of a 2-tile double bed (flush along x = +0.50 to meet right tile).
        FurnitureShape::DoubleBedLeft => vec![
            // Left outer posts
            IsoBox {
                min: [-0.46, -0.46, 0.0],
                max: [-0.36, -0.36, 0.48],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.46, 0.36, 0.0],
                max: [-0.36, 0.46, 0.84],
                base_rgb: trim,
            },
            // Left wooden base plinth & headboard half
            IsoBox {
                min: [-0.46, -0.46, 0.14],
                max: [0.48, 0.46, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.44, 0.38, 0.28],
                max: [0.48, 0.46, 0.78],
                base_rgb: trim,
            },
            // Left footboard half
            IsoBox {
                min: [-0.44, -0.46, 0.28],
                max: [0.48, -0.40, 0.42],
                base_rgb: trim,
            },
            // Left mattress half
            IsoBox {
                min: [-0.42, -0.40, 0.28],
                max: [0.48, 0.38, 0.46],
                base_rgb: primary,
            },
            // Single left pillow
            IsoBox {
                min: [-0.34, 0.16, 0.46],
                max: [0.34, 0.34, 0.56],
                base_rgb: accent,
            },
            // Folded runner blanket (left half)
            IsoBox {
                min: [-0.41, -0.38, 0.46],
                max: [0.48, -0.10, 0.51],
                base_rgb: accent,
            },
        ],
        // Right tile half of a 2-tile double bed (flush along x = -0.50 to meet left tile).
        FurnitureShape::DoubleBedRight => vec![
            // Right outer posts
            IsoBox {
                min: [0.36, -0.46, 0.0],
                max: [0.46, -0.36, 0.48],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.36, 0.36, 0.0],
                max: [0.46, 0.46, 0.84],
                base_rgb: trim,
            },
            // Right wooden base plinth & headboard half
            IsoBox {
                min: [-0.48, -0.46, 0.14],
                max: [0.46, 0.46, 0.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.48, 0.38, 0.28],
                max: [0.44, 0.46, 0.78],
                base_rgb: trim,
            },
            // Right footboard half
            IsoBox {
                min: [-0.48, -0.46, 0.28],
                max: [0.44, -0.40, 0.42],
                base_rgb: trim,
            },
            // Right mattress half
            IsoBox {
                min: [-0.48, -0.40, 0.28],
                max: [0.42, 0.38, 0.46],
                base_rgb: primary,
            },
            // Single right pillow
            IsoBox {
                min: [-0.34, 0.16, 0.46],
                max: [0.34, 0.34, 0.56],
                base_rgb: accent,
            },
            // Folded runner blanket (right half)
            IsoBox {
                min: [-0.48, -0.38, 0.46],
                max: [0.41, -0.10, 0.51],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Fridge => vec![
            // Base toe kick
            IsoBox {
                min: [-0.36, -0.34, 0.0],
                max: [0.36, 0.34, 0.08],
                base_rgb: trim,
            },
            // Main lower refrigerator compartment
            IsoBox {
                min: [-0.38, -0.36, 0.08],
                max: [0.38, 0.36, 0.78],
                base_rgb: primary,
            },
            // Recessed door divider gasket
            IsoBox {
                min: [-0.36, -0.35, 0.78],
                max: [0.36, 0.35, 0.82],
                base_rgb: trim,
            },
            // Upper freezer compartment
            IsoBox {
                min: [-0.38, -0.36, 0.82],
                max: [0.38, 0.36, 1.16],
                base_rgb: primary,
            },
            // Top trim cap
            IsoBox {
                min: [-0.36, -0.34, 1.16],
                max: [0.36, 0.34, 1.20],
                base_rgb: accent,
            },
            // Vertical handles on front (-y) face
            IsoBox {
                min: [-0.30, -0.41, 0.34],
                max: [-0.24, -0.36, 0.72],
                base_rgb: accent,
            },
            IsoBox {
                min: [-0.30, -0.41, 0.88],
                max: [-0.24, -0.36, 1.08],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Counter => vec![
            // Recessed toe kick
            IsoBox {
                min: [-0.44, -0.38, 0.0],
                max: [0.44, 0.44, 0.08],
                base_rgb: trim,
            },
            // Cabinet carcass
            IsoBox {
                min: [-0.46, -0.42, 0.08],
                max: [0.46, 0.46, 0.56],
                base_rgb: primary,
            },
            // Front drawer handle bar
            IsoBox {
                min: [-0.18, -0.46, 0.44],
                max: [0.18, -0.42, 0.48],
                base_rgb: trim,
            },
            // Overhanging countertop slab
            IsoBox {
                min: [-0.48, -0.46, 0.56],
                max: [0.48, 0.48, 0.64],
                base_rgb: accent,
            },
            // Rear backsplash lip
            IsoBox {
                min: [-0.48, 0.40, 0.64],
                max: [0.48, 0.48, 0.74],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Stove => vec![
            // Oven body
            IsoBox {
                min: [-0.44, -0.42, 0.0],
                max: [0.44, 0.44, 0.58],
                base_rgb: primary,
            },
            // Oven door glass window
            IsoBox {
                min: [-0.28, -0.45, 0.16],
                max: [0.28, -0.42, 0.42],
                base_rgb: trim,
            },
            // Oven handle bar
            IsoBox {
                min: [-0.30, -0.47, 0.46],
                max: [0.30, -0.43, 0.50],
                base_rgb: accent,
            },
            // Cooktop deck
            IsoBox {
                min: [-0.46, -0.44, 0.58],
                max: [0.46, 0.46, 0.64],
                base_rgb: accent,
            },
            // Four burner grates
            IsoBox {
                min: [-0.34, -0.30, 0.64],
                max: [-0.10, -0.06, 0.67],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.10, -0.30, 0.64],
                max: [0.34, -0.06, 0.67],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.34, 0.06, 0.64],
                max: [-0.10, 0.30, 0.67],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.10, 0.06, 0.64],
                max: [0.34, 0.30, 0.67],
                base_rgb: trim,
            },
            // Rear control console riser
            IsoBox {
                min: [-0.44, 0.34, 0.64],
                max: [0.44, 0.46, 0.84],
                base_rgb: primary,
            },
        ],
        FurnitureShape::MealPlate => vec![
            // Foot ring
            IsoBox {
                min: [-0.18, -0.18, 0.0],
                max: [0.18, 0.18, 0.04],
                base_rgb: trim,
            },
            // Ceramic plate platter
            IsoBox {
                min: [-0.28, -0.28, 0.04],
                max: [0.28, 0.28, 0.09],
                base_rgb: primary,
            },
            // Plated entree mound
            IsoBox {
                min: [-0.16, -0.14, 0.09],
                max: [0.12, 0.14, 0.17],
                base_rgb: accent,
            },
            // Side garnish
            IsoBox {
                min: [0.06, -0.16, 0.09],
                max: [0.20, 0.02, 0.15],
                base_rgb: trim,
            },
        ],
        FurnitureShape::WallPhone => vec![
            // Wall-mounted backplate
            IsoBox {
                min: [-0.16, 0.28, 0.56],
                max: [0.16, 0.44, 0.94],
                base_rgb: primary,
            },
            // Keypad faceplate
            IsoBox {
                min: [-0.10, 0.24, 0.62],
                max: [0.10, 0.28, 0.82],
                base_rgb: accent,
            },
            // Handset body on left cradle
            IsoBox {
                min: [-0.24, 0.22, 0.60],
                max: [-0.14, 0.34, 0.96],
                base_rgb: trim,
            },
            // Handset ear/mouth caps
            IsoBox {
                min: [-0.26, 0.18, 0.86],
                max: [-0.14, 0.34, 0.98],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.26, 0.18, 0.58],
                max: [-0.14, 0.34, 0.68],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Mirror => vec![
            // Wooden back frame against the wall
            IsoBox {
                min: [-0.27, 0.40, 0.50],
                max: [0.27, 0.46, 1.22],
                base_rgb: trim,
            },
            // Carved crest along the top and a narrow ledge along the bottom
            IsoBox {
                min: [-0.31, 0.38, 1.20],
                max: [0.31, 0.46, 1.28],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.31, 0.36, 0.46],
                max: [0.31, 0.46, 0.52],
                base_rgb: trim,
            },
            // Bevel: the glass's ground edge, a shade darker than its face
            IsoBox {
                min: [-0.23, 0.37, 0.55],
                max: [0.23, 0.40, 1.18],
                base_rgb: shade(primary, 3, 4),
            },
            // Glass face
            IsoBox {
                min: [-0.20, 0.36, 0.58],
                max: [0.20, 0.37, 1.15],
                base_rgb: primary,
            },
            // Reflections: a long streak and a short one, stepped up the glass on a slant
            IsoBox {
                min: [-0.15, 0.355, 0.88],
                max: [-0.10, 0.36, 1.10],
                base_rgb: accent,
            },
            IsoBox {
                min: [-0.09, 0.355, 0.76],
                max: [-0.04, 0.36, 1.02],
                base_rgb: accent,
            },
            IsoBox {
                min: [0.05, 0.355, 0.64],
                max: [0.08, 0.36, 0.80],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Window => vec![
            // Frame against the wall, the glass set into it
            IsoBox {
                min: [-0.38, 0.40, 0.46],
                max: [0.38, 0.46, 1.32],
                base_rgb: trim,
            },
            // Glass
            IsoBox {
                min: [-0.32, 0.37, 0.52],
                max: [0.32, 0.40, 1.26],
                base_rgb: primary,
            },
            // Muntins: one up the middle, one across, in front of the glass
            IsoBox {
                min: [-0.02, 0.355, 0.52],
                max: [0.02, 0.37, 1.26],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.32, 0.355, 0.87],
                max: [0.32, 0.37, 0.91],
                base_rgb: trim,
            },
            // Sill along the bottom, standing out into the room
            IsoBox {
                min: [-0.42, 0.30, 0.42],
                max: [0.42, 0.46, 0.48],
                base_rgb: trim,
            },
            // A glint of sky in the upper panes
            IsoBox {
                min: [-0.26, 0.365, 1.02],
                max: [-0.20, 0.37, 1.20],
                base_rgb: accent,
            },
            IsoBox {
                min: [0.12, 0.365, 1.08],
                max: [0.16, 0.37, 1.20],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Houseplant => vec![
            // Pot, narrowing to its foot
            IsoBox {
                min: [-0.13, -0.13, 0.0],
                max: [0.13, 0.13, 0.10],
                base_rgb: shade(primary, 3, 4),
            },
            IsoBox {
                min: [-0.17, -0.17, 0.10],
                max: [0.17, 0.17, 0.32],
                base_rgb: primary,
            },
            // Rim
            IsoBox {
                min: [-0.20, -0.20, 0.32],
                max: [0.20, 0.20, 0.38],
                base_rgb: trim,
            },
            // The fern: a crown of fronds, spreading out over the rim, and a tuft above them
            IsoBox {
                min: [-0.18, -0.18, 0.38],
                max: [0.18, 0.18, 0.64],
                base_rgb: accent,
            },
            IsoBox {
                min: [-0.34, -0.08, 0.46],
                max: [-0.18, 0.08, 0.58],
                base_rgb: shade(accent, 4, 5),
            },
            IsoBox {
                min: [0.18, -0.08, 0.46],
                max: [0.34, 0.08, 0.58],
                base_rgb: shade(accent, 4, 5),
            },
            IsoBox {
                min: [-0.08, -0.34, 0.46],
                max: [0.08, -0.18, 0.58],
                base_rgb: shade(accent, 4, 5),
            },
            IsoBox {
                min: [-0.08, 0.18, 0.46],
                max: [0.08, 0.34, 0.58],
                base_rgb: shade(accent, 4, 5),
            },
            IsoBox {
                min: [-0.09, -0.09, 0.64],
                max: [0.09, 0.09, 0.80],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Shower => vec![
            // Porcelain shower base pan
            IsoBox {
                min: [-0.46, -0.46, 0.0],
                max: [0.46, 0.46, 0.10],
                base_rgb: primary,
            },
            // Rear tiled wall
            IsoBox {
                min: [-0.46, 0.38, 0.10],
                max: [0.46, 0.46, 1.18],
                base_rgb: primary,
            },
            // Right privacy side wall
            IsoBox {
                min: [0.38, -0.44, 0.10],
                max: [0.46, 0.46, 1.18],
                base_rgb: primary,
            },
            // Frosted glass left panel
            IsoBox {
                min: [-0.46, -0.44, 0.10],
                max: [-0.40, 0.40, 1.14],
                base_rgb: accent,
            },
            // Chrome mixing valve
            IsoBox {
                min: [-0.08, 0.32, 0.56],
                max: [0.08, 0.38, 0.68],
                base_rgb: trim,
            },
            // Overhead shower riser & head
            IsoBox {
                min: [-0.04, 0.22, 1.04],
                max: [0.04, 0.38, 1.10],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.10, 0.14, 0.98],
                max: [0.10, 0.26, 1.04],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Toilet => vec![
            // Porcelain pedestal base
            IsoBox {
                min: [-0.18, -0.24, 0.0],
                max: [0.18, 0.16, 0.26],
                base_rgb: primary,
            },
            // Bowl & seat rim
            IsoBox {
                min: [-0.24, -0.32, 0.26],
                max: [0.24, 0.18, 0.42],
                base_rgb: primary,
            },
            IsoBox {
                min: [-0.22, -0.30, 0.42],
                max: [0.22, 0.14, 0.46],
                base_rgb: accent,
            },
            // Rear cistern tank & lid
            IsoBox {
                min: [-0.24, 0.14, 0.42],
                max: [0.24, 0.34, 0.82],
                base_rgb: primary,
            },
            IsoBox {
                min: [-0.26, 0.12, 0.82],
                max: [0.26, 0.36, 0.86],
                base_rgb: accent,
            },
            // Chrome flush handle
            IsoBox {
                min: [-0.30, 0.18, 0.72],
                max: [-0.24, 0.24, 0.77],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Sofa => vec![
            // Timber plinth base
            IsoBox {
                min: [-0.46, -0.34, 0.0],
                max: [0.46, 0.34, 0.14],
                base_rgb: trim,
            },
            // Plush twin seat cushions
            IsoBox {
                min: [-0.40, -0.34, 0.14],
                max: [-0.01, 0.22, 0.36],
                base_rgb: primary,
            },
            IsoBox {
                min: [0.01, -0.34, 0.14],
                max: [0.40, 0.22, 0.36],
                base_rgb: primary,
            },
            // Left and right armrests
            IsoBox {
                min: [-0.46, -0.34, 0.14],
                max: [-0.36, 0.34, 0.50],
                base_rgb: accent,
            },
            IsoBox {
                min: [0.36, -0.34, 0.14],
                max: [0.46, 0.34, 0.50],
                base_rgb: accent,
            },
            // High cushioned backrest
            IsoBox {
                min: [-0.42, 0.20, 0.36],
                max: [0.42, 0.36, 0.76],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Television => vec![
            // Media stand legs
            IsoBox {
                min: [-0.38, -0.26, 0.0],
                max: [-0.30, -0.18, 0.24],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.30, -0.26, 0.0],
                max: [0.38, -0.18, 0.24],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.38, 0.18, 0.0],
                max: [-0.30, 0.26, 0.24],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.30, 0.18, 0.0],
                max: [0.38, 0.26, 0.24],
                base_rgb: trim,
            },
            // CRT cabinet housing
            IsoBox {
                min: [-0.40, -0.28, 0.24],
                max: [0.40, 0.28, 0.80],
                base_rgb: primary,
            },
            // Recessed glass screen on front (-y) face
            IsoBox {
                min: [-0.32, -0.32, 0.34],
                max: [0.16, -0.27, 0.72],
                base_rgb: accent,
            },
            // Right-side speaker grille / dial column
            IsoBox {
                min: [0.20, -0.31, 0.36],
                max: [0.34, -0.27, 0.70],
                base_rgb: trim,
            },
        ],
        FurnitureShape::Bookshelf => vec![
            // Main upright timber frame
            IsoBox {
                min: [-0.42, 0.04, 0.0],
                max: [0.42, 0.42, 1.18],
                base_rgb: primary,
            },
            // Lower, middle, and upper book rows
            IsoBox {
                min: [-0.36, -0.02, 0.16],
                max: [0.36, 0.10, 0.40],
                base_rgb: accent,
            },
            IsoBox {
                min: [-0.36, -0.02, 0.48],
                max: [0.36, 0.10, 0.72],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.36, -0.02, 0.80],
                max: [0.36, 0.10, 1.04],
                base_rgb: accent,
            },
            // Crown molding top cap
            IsoBox {
                min: [-0.45, 0.0, 1.14],
                max: [0.45, 0.44, 1.22],
                base_rgb: trim,
            },
        ],
        FurnitureShape::FloorLamp => vec![
            // Weighted plinth base
            IsoBox {
                min: [-0.20, -0.20, 0.0],
                max: [0.20, 0.20, 0.08],
                base_rgb: trim,
            },
            // Slender upright stem
            IsoBox {
                min: [-0.04, -0.04, 0.08],
                max: [0.04, 0.04, 0.90],
                base_rgb: trim,
            },
            // Lower lampshade tier
            IsoBox {
                min: [-0.24, -0.24, 0.86],
                max: [0.24, 0.24, 1.06],
                base_rgb: primary,
            },
            // Upper tapered lampshade cap
            IsoBox {
                min: [-0.16, -0.16, 1.06],
                max: [0.16, 0.16, 1.18],
                base_rgb: accent,
            },
        ],
        FurnitureShape::TrashCan => vec![
            // Base bin cylinder-box
            IsoBox {
                min: [-0.20, -0.20, 0.0],
                max: [0.20, 0.20, 0.48],
                base_rgb: primary,
            },
            // Foot pedal
            IsoBox {
                min: [-0.08, -0.26, 0.02],
                max: [0.08, -0.20, 0.08],
                base_rgb: trim,
            },
            // Rim collar & domed lid
            IsoBox {
                min: [-0.23, -0.23, 0.48],
                max: [0.23, 0.23, 0.56],
                base_rgb: trim,
            },
            IsoBox {
                min: [-0.18, -0.18, 0.56],
                max: [0.18, 0.18, 0.62],
                base_rgb: accent,
            },
        ],
        FurnitureShape::FrontDoor => vec![
            // Outer door jamb left & right
            IsoBox {
                min: [-0.46, -0.08, 0.0],
                max: [-0.36, 0.08, 1.24],
                base_rgb: trim,
            },
            IsoBox {
                min: [0.36, -0.08, 0.0],
                max: [0.46, 0.08, 1.24],
                base_rgb: trim,
            },
            // Top lintel
            IsoBox {
                min: [-0.46, -0.08, 1.16],
                max: [0.46, 0.08, 1.26],
                base_rgb: trim,
            },
            // Solid door leaf
            IsoBox {
                min: [-0.36, -0.05, 0.0],
                max: [0.36, 0.05, 1.16],
                base_rgb: primary,
            },
            // Upper glass fanlight inset
            IsoBox {
                min: [-0.22, -0.07, 0.72],
                max: [0.22, 0.07, 1.04],
                base_rgb: accent,
            },
            // Brass doorknob
            IsoBox {
                min: [0.22, -0.10, 0.50],
                max: [0.30, 0.10, 0.58],
                base_rgb: accent,
            },
        ],
        FurnitureShape::Mailbox => vec![
            // Wooden post
            IsoBox {
                min: [-0.07, -0.07, 0.0],
                max: [0.07, 0.07, 0.68],
                base_rgb: trim,
            },
            // Cross support bracket
            IsoBox {
                min: [-0.14, -0.18, 0.64],
                max: [0.14, 0.18, 0.70],
                base_rgb: trim,
            },
            // Horizontal mailbox body
            IsoBox {
                min: [-0.16, -0.28, 0.70],
                max: [0.16, 0.28, 0.96],
                base_rgb: primary,
            },
            // Curved/stepped roof crown
            IsoBox {
                min: [-0.13, -0.28, 0.96],
                max: [0.13, 0.28, 1.02],
                base_rgb: primary,
            },
            // Side mail flag arm
            IsoBox {
                min: [0.16, -0.16, 0.78],
                max: [0.22, -0.08, 1.04],
                base_rgb: accent,
            },
        ],
    }
}
