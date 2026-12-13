use std::collections::HashMap;

use crate::css::parser::Color;
use crate::css::tokenizer::CssToken;

/// Valeur de la propriété `display`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Display {
    #[default]
    Inline,
    Block,
    InlineBlock,
    Flex,
    Grid,
    None,
}

/// Valeur de la propriété `position`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Position {
    #[default]
    Static,
    Relative,
    Absolute,
    Fixed,
}

/// Valeur de `box-sizing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BoxSizing {
    #[default]
    ContentBox,
    BorderBox,
}

/// Valeur de `visibility`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Visibility {
    #[default]
    Visible,
    Hidden,
    Collapse,
}

/// Valeur de `overflow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overflow {
    #[default]
    Visible,
    Hidden,
    Scroll,
    Auto,
}

/// Valeur de `text-decoration`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextDecoration {
    #[default]
    None,
    Underline,
    LineThrough,
}

/// Piste CSS Grid (`px`, `%`, `fr`, `minmax`, `auto`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GridTrack {
    Auto,
    Px(f64),
    Percent(f64),
    Fr(f64),
    MinMax(f64, f64),
}

/// Placement CSS Grid (`grid-column` / `grid-row`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GridPlacement {
    pub start: Option<i32>,
    pub end: Option<i32>,
}

/// Opération `transform` CSS3.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TransformOp {
    Translate(Dimension, Dimension),
    TranslateX(Dimension),
    TranslateY(Dimension),
    Scale(f64, f64),
    Rotate(f64),
    Skew(f64, f64),
}

/// Ombre portée `box-shadow`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    pub offset_x: f64,
    pub offset_y: f64,
    pub blur: f64,
    pub spread: f64,
    pub color: Color,
    pub inset: bool,
}

/// Image ou dégradé de fond (`background-image`).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum BackgroundImage {
    #[default]
    None,
    Url(String),
    LinearGradient {
        angle_deg: f64,
        stops: Vec<(Color, Option<f64>)>,
    },
}

/// Transition CSS3 (`transition`).
#[derive(Debug, Clone, PartialEq)]
pub struct TransitionSpec {
    pub property: String,
    pub duration_ms: f64,
    pub timing: String,
    pub delay_ms: f64,
}

/// Animation CSS3 (`animation`).
#[derive(Debug, Clone, PartialEq)]
pub struct AnimationSpec {
    pub name: String,
    pub duration_ms: f64,
    pub iteration_count: f64,
    pub timing: String,
}

/// Règle `@keyframes`.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyframesRule {
    pub name: String,
    pub stops: Vec<(f64, Vec<crate::css::parser::Declaration>)>,
}

/// Règle `@font-face`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FontFaceRule {
    pub family: String,
    pub src: String,
    pub weight: FontWeight,
    pub style: FontStyle,
}

/// Gestion des espaces (`white-space`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WhiteSpace {
    #[default]
    Normal,
    Nowrap,
    Pre,
    PreWrap,
    PreLine,
}

/// Transformation de casse (`text-transform`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextTransform {
    #[default]
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

/// Curseur souris (`cursor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cursor {
    #[default]
    Auto,
    Default,
    Pointer,
    Text,
    Move,
    NotAllowed,
}

/// Dimension résolue ou automatique (`px`, `%`, `calc(% + px)`, `auto`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Dimension {
    #[default]
    Auto,
    Px(f64),
    Percent(f64),
    Calc {
        px: f64,
        percent: f64,
    },
}

/// Tailles sur les 4 côtés (`top`, `right`, `bottom`, `left`) en pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EdgeSizes {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

impl EdgeSizes {
    pub const ZERO: Self = Self {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    };
}

/// Style de bordure CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BorderStyle {
    #[default]
    None,
    Solid,
    Dashed,
    Dotted,
    Double,
}

/// Description complète d'un côté de bordure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderSide {
    pub width: f64,
    pub style: BorderStyle,
    pub color: Color,
}

impl Default for BorderSide {
    fn default() -> Self {
        Self {
            width: 0.0,
            style: BorderStyle::None,
            color: Color::rgb(0, 0, 0),
        }
    }
}

/// Bordures sur les 4 côtés.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BorderEdges {
    pub top: BorderSide,
    pub right: BorderSide,
    pub bottom: BorderSide,
    pub left: BorderSide,
}

/// Graisse de police (`normal` = 400, `bold` = 700).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontWeight(pub u16);

impl Default for FontWeight {
    fn default() -> Self {
        Self::NORMAL
    }
}

impl FontWeight {
    pub const NORMAL: Self = Self(400);
    pub const BOLD: Self = Self(700);
}

/// Style de police (`normal` ou `italic`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FontStyle {
    #[default]
    Normal,
    Italic,
}

/// Alignement horizontal du texte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    #[default]
    Left,
    Right,
    Center,
    Justify,
}

/// Direction principale d'un conteneur Flex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlexDirection {
    #[default]
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

/// Alignement sur l'axe principal Flex (`justify-content`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JustifyContent {
    #[default]
    FlexStart,
    FlexEnd,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// Alignement sur l'axe transversal Flex (`align-items`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlignItems {
    #[default]
    Stretch,
    FlexStart,
    FlexEnd,
    Center,
    Baseline,
}

/// Retour à la ligne Flex (`flex-wrap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlexWrap {
    #[default]
    Nowrap,
    Wrap,
    WrapReverse,
}

/// Style calculé complet d'un nœud DOM, prêt pour le moteur de Layout (Phase 3).
#[derive(Debug, Clone, PartialEq)]
pub struct ComputedStyle {
    // Affichage & positionnement
    pub display: Display,
    pub position: Position,
    pub box_sizing: BoxSizing,
    pub visibility: Visibility,
    pub overflow: Overflow,
    pub opacity: f64,
    pub z_index: Option<i32>,
    pub top: Dimension,
    pub right: Dimension,
    pub bottom: Dimension,
    pub left: Dimension,

    // Box Model
    pub width: Dimension,
    pub height: Dimension,
    pub min_width: Dimension,
    pub max_width: Dimension,
    pub min_height: Dimension,
    pub max_height: Dimension,
    pub margin: EdgeSizes,
    pub padding: EdgeSizes,
    pub border: BorderEdges,
    pub border_radius: [f64; 4],

    // Typographie & couleurs (héritables sauf background_color)
    pub color: Color,
    pub background_color: Color,
    pub font_size: f64,
    pub font_weight: FontWeight,
    pub font_style: FontStyle,
    pub font_family: String,
    pub line_height: f64,
    pub text_align: TextAlign,
    pub text_decoration: TextDecoration,
    pub text_transform: TextTransform,
    pub white_space: WhiteSpace,
    pub letter_spacing: f64,

    // Flexbox
    pub flex_direction: FlexDirection,
    pub justify_content: JustifyContent,
    pub align_items: AlignItems,
    pub flex_wrap: FlexWrap,
    pub flex_grow: f64,
    pub flex_shrink: f64,
    pub flex_basis: Dimension,
    pub gap: f64,

    // CSS Grid
    pub grid_template_columns: Vec<GridTrack>,
    pub grid_template_rows: Vec<GridTrack>,
    pub grid_column: GridPlacement,
    pub grid_row: GridPlacement,
    pub row_gap: f64,
    pub column_gap: f64,

    // Effets visuels, animations & interactions CSS3
    pub background_image: BackgroundImage,
    pub box_shadow: Vec<BoxShadow>,
    pub transform: Vec<TransformOp>,
    pub transition: Vec<TransitionSpec>,
    pub animation: Vec<AnimationSpec>,
    pub cursor: Cursor,
    pub pointer_events: bool,

    // Pseudo-éléments & Custom Properties (`--var`)
    pub content: Option<String>,
    pub custom_properties: HashMap<String, Vec<CssToken>>,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        Self::initial()
    }
}

impl ComputedStyle {
    /// Valeurs initiales CSS par défaut.
    pub fn initial() -> Self {
        Self {
            display: Display::Inline,
            position: Position::Static,
            box_sizing: BoxSizing::ContentBox,
            visibility: Visibility::Visible,
            overflow: Overflow::Visible,
            opacity: 1.0,
            z_index: None,
            top: Dimension::Auto,
            right: Dimension::Auto,
            bottom: Dimension::Auto,
            left: Dimension::Auto,
            width: Dimension::Auto,
            height: Dimension::Auto,
            min_width: Dimension::Auto,
            max_width: Dimension::Auto,
            min_height: Dimension::Auto,
            max_height: Dimension::Auto,
            margin: EdgeSizes::ZERO,
            padding: EdgeSizes::ZERO,
            border: BorderEdges::default(),
            border_radius: [0.0; 4],
            color: Color::rgb(0, 0, 0),
            background_color: Color::rgba(0, 0, 0, 0),
            font_size: 16.0,
            font_weight: FontWeight::NORMAL,
            font_style: FontStyle::Normal,
            font_family: "sans-serif".to_string(),
            line_height: 19.2, // 1.2 * 16px
            text_align: TextAlign::Left,
            text_decoration: TextDecoration::None,
            text_transform: TextTransform::None,
            white_space: WhiteSpace::Normal,
            letter_spacing: 0.0,
            flex_direction: FlexDirection::Row,
            justify_content: JustifyContent::FlexStart,
            align_items: AlignItems::Stretch,
            flex_wrap: FlexWrap::Nowrap,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Dimension::Auto,
            gap: 0.0,
            grid_template_columns: Vec::new(),
            grid_template_rows: Vec::new(),
            grid_column: GridPlacement::default(),
            grid_row: GridPlacement::default(),
            row_gap: 0.0,
            column_gap: 0.0,
            background_image: BackgroundImage::None,
            box_shadow: Vec::new(),
            transform: Vec::new(),
            transition: Vec::new(),
            animation: Vec::new(),
            cursor: Cursor::Auto,
            pointer_events: true,
            content: None,
            custom_properties: HashMap::new(),
        }
    }

    /// Crée un style initial en héritant des propriétés héritables du parent.
    pub fn inherit_from(parent: &Self) -> Self {
        let mut style = Self::initial();
        style.color = parent.color;
        style.visibility = parent.visibility;
        style.font_size = parent.font_size;
        style.font_weight = parent.font_weight;
        style.font_style = parent.font_style;
        style.font_family = parent.font_family.clone();
        style.line_height = parent.line_height;
        style.text_align = parent.text_align;
        style.text_transform = parent.text_transform;
        style.white_space = parent.white_space;
        style.letter_spacing = parent.letter_spacing;
        style.cursor = parent.cursor;
        style.pointer_events = parent.pointer_events;
        style.custom_properties = parent.custom_properties.clone();
        style
    }
}
