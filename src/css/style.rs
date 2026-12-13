use crate::css::parser::Color;

/// Valeur de la propriété `display`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Display {
    #[default]
    Inline,
    Block,
    InlineBlock,
    Flex,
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

/// Dimension résolue ou automatique (`px`, `%`, `auto`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Dimension {
    #[default]
    Auto,
    Px(f64),
    Percent(f64),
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
    pub z_index: Option<i32>,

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

    // Typographie & couleurs (héritables sauf background_color)
    pub color: Color,
    pub background_color: Color,
    pub font_size: f64,
    pub font_weight: FontWeight,
    pub font_style: FontStyle,
    pub line_height: f64,
    pub text_align: TextAlign,

    // Flexbox
    pub flex_direction: FlexDirection,
    pub justify_content: JustifyContent,
    pub align_items: AlignItems,
    pub flex_wrap: FlexWrap,
    pub gap: f64,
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
            z_index: None,
            width: Dimension::Auto,
            height: Dimension::Auto,
            min_width: Dimension::Auto,
            max_width: Dimension::Auto,
            min_height: Dimension::Auto,
            max_height: Dimension::Auto,
            margin: EdgeSizes::ZERO,
            padding: EdgeSizes::ZERO,
            border: BorderEdges::default(),
            color: Color::rgb(0, 0, 0),
            background_color: Color::rgba(0, 0, 0, 0),
            font_size: 16.0,
            font_weight: FontWeight::NORMAL,
            font_style: FontStyle::Normal,
            line_height: 19.2, // 1.2 * 16px
            text_align: TextAlign::Left,
            flex_direction: FlexDirection::Row,
            justify_content: JustifyContent::FlexStart,
            align_items: AlignItems::Stretch,
            flex_wrap: FlexWrap::Nowrap,
            gap: 0.0,
        }
    }

    /// Crée un style initial en héritant des propriétés héritables du parent.
    pub fn inherit_from(parent: &Self) -> Self {
        let mut style = Self::initial();
        style.color = parent.color;
        style.font_size = parent.font_size;
        style.font_weight = parent.font_weight;
        style.font_style = parent.font_style;
        style.line_height = parent.line_height;
        style.text_align = parent.text_align;
        style
    }
}
