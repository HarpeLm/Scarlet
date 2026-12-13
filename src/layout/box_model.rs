use crate::css::{ComputedStyle, Display, EdgeSizes, StyledTree};
use crate::dom::{Document, NodeData, NodeId};

/// Rectangle 2D en pixels logiques.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn expanded_by(self, edge: EdgeSizes) -> Self {
        Self {
            x: self.x - edge.left,
            y: self.y - edge.top,
            width: self.width + edge.left + edge.right,
            height: self.height + edge.top + edge.bottom,
        }
    }
}

/// Dimensions complètes du Box Model CSS pour une boîte.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Dimensions {
    pub content: Rect,
    pub padding: EdgeSizes,
    pub border: EdgeSizes,
    pub margin: EdgeSizes,
}

impl Dimensions {
    pub fn padding_box(&self) -> Rect {
        self.content.expanded_by(self.padding)
    }

    pub fn border_box(&self) -> Rect {
        self.padding_box().expanded_by(self.border)
    }

    pub fn margin_box(&self) -> Rect {
        self.border_box().expanded_by(self.margin)
    }
}

/// Ligne de texte découpée par le moteur de line-breaking.
#[derive(Debug, Clone, PartialEq)]
pub struct TextFragment {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Type d'une boîte dans le Layout Tree.
#[derive(Debug, Clone, PartialEq)]
pub enum BoxType {
    Block(NodeId),
    Inline(NodeId),
    InlineBlock(NodeId),
    Flex(NodeId),
    Text {
        node_id: NodeId,
        text: String,
        fragments: Vec<TextFragment>,
    },
    AnonymousBlock,
}

/// Nœud du Layout Tree portant son style calculé et ses dimensions résolues.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutBox {
    pub box_type: BoxType,
    pub style: ComputedStyle,
    pub dimensions: Dimensions,
    pub children: Vec<LayoutBox>,
}

impl LayoutBox {
    pub fn new(box_type: BoxType, style: ComputedStyle) -> Self {
        Self {
            box_type,
            style,
            dimensions: Dimensions::default(),
            children: Vec::new(),
        }
    }

    pub fn node_id(&self) -> Option<NodeId> {
        match &self.box_type {
            BoxType::Block(id)
            | BoxType::Inline(id)
            | BoxType::InlineBlock(id)
            | BoxType::Flex(id)
            | BoxType::Text { node_id: id, .. } => Some(*id),
            BoxType::AnonymousBlock => None,
        }
    }

    /// Retourne le conteneur inline où insérer un enfant inline (crée une boîte anonyme si besoin).
    fn get_inline_container(&mut self) -> &mut LayoutBox {
        match self.box_type {
            BoxType::Inline(_) | BoxType::AnonymousBlock => self,
            BoxType::Block(_) | BoxType::InlineBlock(_) | BoxType::Flex(_) => {
                let needs_anon = !matches!(
                    self.children.last().map(|c| &c.box_type),
                    Some(BoxType::AnonymousBlock)
                );
                if needs_anon {
                    self.children.push(LayoutBox::new(
                        BoxType::AnonymousBlock,
                        ComputedStyle::initial(),
                    ));
                }
                self.children.last_mut().unwrap()
            }
            BoxType::Text { .. } => self,
        }
    }
}

/// Construit le Layout Tree à partir du DOM et du `StyledTree` en ignorant `display: none`.
pub fn build_layout_tree(doc: &Document, styled: &StyledTree) -> Option<LayoutBox> {
    let mut root_children = Vec::new();
    for child in doc.children(doc.root) {
        if let Some(b) = build_node_box(doc, child, styled) {
            root_children.push(b);
        }
    }
    if root_children.len() == 1 {
        return root_children.pop();
    }
    if root_children.is_empty() {
        return None;
    }
    let mut root = LayoutBox::new(BoxType::AnonymousBlock, ComputedStyle::initial());
    root.style.display = Display::Block;
    root.children = root_children;
    Some(root)
}

fn build_node_box(doc: &Document, node_id: NodeId, styled: &StyledTree) -> Option<LayoutBox> {
    let node = doc.get(node_id);
    let style = styled.style(node_id)?.clone();

    match &node.data {
        NodeData::Element { .. } => {
            if style.display == Display::None {
                return None;
            }
            let box_type = match style.display {
                Display::Block | Display::Grid => BoxType::Block(node_id),
                Display::Inline => BoxType::Inline(node_id),
                Display::InlineBlock => BoxType::InlineBlock(node_id),
                Display::Flex => BoxType::Flex(node_id),
                Display::None => return None,
            };
            let mut layout_box = LayoutBox::new(box_type, style);
            let is_flex = matches!(layout_box.box_type, BoxType::Flex(_));

            for child_id in doc.children(node_id) {
                let Some(child_box) = build_node_box(doc, child_id, styled) else {
                    continue;
                };
                if is_flex {
                    // Les enfants directs d'un conteneur Flex sont des flex items sans boîte anonyme intermédiaire.
                    layout_box.children.push(child_box);
                } else {
                    match child_box.style.display {
                        Display::Block | Display::Flex | Display::Grid => {
                            layout_box.children.push(child_box);
                        }
                        Display::Inline | Display::InlineBlock => {
                            layout_box.get_inline_container().children.push(child_box);
                        }
                        Display::None => {}
                    }
                }
            }
            Some(layout_box)
        }
        NodeData::Text(span) => {
            let raw = doc.text_slice(*span);
            let collapsed = collapse_whitespace(raw);
            if collapsed.is_empty() {
                return None;
            }
            Some(LayoutBox::new(
                BoxType::Text {
                    node_id,
                    text: collapsed,
                    fragments: Vec::new(),
                },
                style,
            ))
        }
        _ => None,
    }
}

fn collapse_whitespace(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_ws = false;
    for c in input.chars() {
        if c.is_ascii_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(c);
            prev_ws = false;
        }
    }
    if out == " " {
        out.clear();
    }
    out
}
