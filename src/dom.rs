use std::fmt::Write;

/// Identifiant léger d'un nœud dans l'arène DOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub usize);

/// Mode de compatibilité du document déterminé par le DOCTYPE.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuirksMode {
    #[default]
    NoQuirks,
    Quirks,
    LimitedQuirks,
}

/// Attribut HTML (`nom="valeur"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub value: String,
}

/// Espace de noms d'un élément DOM (HTML, SVG ou MathML).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Namespace {
    #[default]
    Html,
    Svg,
    MathMl,
}

/// Charge utile spécifique à chaque type de nœud DOM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeData {
    Document,
    DocumentType {
        name: String,
        public_id: String,
        system_id: String,
    },
    Element {
        tag_name: String,
        namespace: Namespace,
        attributes: Vec<Attribute>,
    },
    Text(String),
    Comment(String),
}

/// Nœud stocké dans l'arène du `Document`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub data: NodeData,
}

impl Node {
    /// Retourne le nom de balise si le nœud est un élément.
    pub fn tag_name(&self) -> Option<&str> {
        match &self.data {
            NodeData::Element { tag_name, .. } => Some(tag_name.as_str()),
            _ => None,
        }
    }

    /// Retourne l'espace de noms si le nœud est un élément.
    pub fn namespace(&self) -> Option<Namespace> {
        match &self.data {
            NodeData::Element { namespace, .. } => Some(*namespace),
            _ => None,
        }
    }

    /// Retourne la valeur d'un attribut si le nœud est un élément.
    pub fn get_attribute(&self, name: &str) -> Option<&str> {
        match &self.data {
            NodeData::Element { attributes, .. } => attributes
                .iter()
                .find(|attr| attr.name == name)
                .map(|attr| attr.value.as_str()),
            _ => None,
        }
    }
}

/// Arbre DOM complet basé sur une arène (`Vec<Node>`).
#[derive(Debug, Clone)]
pub struct Document {
    nodes: Vec<Node>,
    pub root: NodeId,
    pub quirks_mode: QuirksMode,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// Crée un nouveau `Document` vide avec son nœud racine (`NodeId(0)`).
    pub fn new() -> Self {
        let root = NodeId(0);
        let root_node = Node {
            id: root,
            parent: None,
            children: Vec::new(),
            data: NodeData::Document,
        };
        Self {
            nodes: vec![root_node],
            root,
            quirks_mode: QuirksMode::NoQuirks,
        }
    }

    /// Alloue un nouveau nœud dans l'arène sans l'attacher.
    pub fn create_node(&mut self, data: NodeData) -> NodeId {
        let id = NodeId(self.nodes.len());
        self.nodes.push(Node {
            id,
            parent: None,
            children: Vec::new(),
            data,
        });
        id
    }

    /// Crée un nœud `Element` dans l'espace de noms HTML.
    pub fn create_element(
        &mut self,
        tag_name: impl Into<String>,
        attributes: Vec<Attribute>,
    ) -> NodeId {
        self.create_element_ns(tag_name, Namespace::Html, attributes)
    }

    /// Crée un nœud `Element` dans un espace de noms donné (`Html`, `Svg`, `MathMl`).
    pub fn create_element_ns(
        &mut self,
        tag_name: impl Into<String>,
        namespace: Namespace,
        attributes: Vec<Attribute>,
    ) -> NodeId {
        self.create_node(NodeData::Element {
            tag_name: tag_name.into(),
            namespace,
            attributes,
        })
    }

    /// Crée un nœud `Text`.
    pub fn create_text(&mut self, text: impl Into<String>) -> NodeId {
        self.create_node(NodeData::Text(text.into()))
    }

    /// Crée un nœud `Comment`.
    pub fn create_comment(&mut self, comment: impl Into<String>) -> NodeId {
        self.create_node(NodeData::Comment(comment.into()))
    }

    /// Accède à un nœud en lecture.
    pub fn get(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }

    /// Accède à un nœud en écriture.
    pub fn get_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.0]
    }

    /// Nombre total de nœuds alloués dans l'arène.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Retourne `true` si le document ne contient que la racine.
    pub fn is_empty(&self) -> bool {
        self.nodes.len() <= 1
    }

    /// Attache `child` à la fin des enfants de `parent` (en le détachant de son ancien parent).
    pub fn append_child(&mut self, parent: NodeId, child: NodeId) {
        self.detach(child);
        self.nodes[child.0].parent = Some(parent);
        self.nodes[parent.0].children.push(child);
    }

    /// Insère `new_child` juste avant `reference_child` sous `parent`.
    pub fn insert_before(&mut self, parent: NodeId, new_child: NodeId, reference_child: NodeId) {
        self.detach(new_child);
        self.nodes[new_child.0].parent = Some(parent);
        let children = &mut self.nodes[parent.0].children;
        if let Some(pos) = children.iter().position(|&id| id == reference_child) {
            children.insert(pos, new_child);
        } else {
            children.push(new_child);
        }
    }

    /// Détache `child` de son parent actuel s'il en a un.
    pub fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        self.nodes[parent.0].children.retain(|&id| id != child);
        if self.nodes[child.0].parent == Some(parent) {
            self.nodes[child.0].parent = None;
        }
    }

    fn detach(&mut self, child: NodeId) {
        if let Some(old_parent) = self.nodes[child.0].parent.take() {
            self.nodes[old_parent.0].children.retain(|&id| id != child);
        }
    }

    /// Ajoute du texte au dernier enfant de `parent` s'il s'agit déjà d'un nœud `Text`,
    /// sinon crée un nouveau nœud `Text`.
    pub fn append_text(&mut self, parent: NodeId, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(&last_child) = self.nodes[parent.0].children.last()
            && let NodeData::Text(existing) = &mut self.nodes[last_child.0].data
        {
            existing.push_str(text);
            return;
        }
        let text_id = self.create_text(text);
        self.append_child(parent, text_id);
    }

    /// Sérialise l'arbre DOM sous forme lisible (style `html5lib-tests`).
    pub fn pretty_print(&self) -> String {
        let mut out = String::new();
        for &child in &self.get(self.root).children {
            self.write_node(child, 0, &mut out);
        }
        out
    }

    fn write_node(&self, id: NodeId, depth: usize, out: &mut String) {
        let indent = "  ".repeat(depth);
        let node = self.get(id);
        match &node.data {
            NodeData::Document => {}
            NodeData::DocumentType {
                name,
                public_id,
                system_id,
            } => {
                if public_id.is_empty() && system_id.is_empty() {
                    let _ = writeln!(out, "{indent}<!DOCTYPE {name}>");
                } else {
                    let _ = writeln!(
                        out,
                        "{indent}<!DOCTYPE {name} \"{public_id}\" \"{system_id}\">"
                    );
                }
            }
            NodeData::Element {
                tag_name,
                namespace,
                attributes,
            } => {
                let ns_prefix = match namespace {
                    Namespace::Html => "",
                    Namespace::Svg => "svg ",
                    Namespace::MathMl => "math ",
                };
                let _ = write!(out, "{indent}<{ns_prefix}{tag_name}");
                let mut sorted_attrs: Vec<&Attribute> = attributes.iter().collect();
                sorted_attrs.sort_by(|a, b| a.name.cmp(&b.name));
                for attr in sorted_attrs {
                    let _ = write!(out, " {}=\"{}\"", attr.name, attr.value);
                }
                let _ = writeln!(out, ">");
                for &child in &node.children {
                    self.write_node(child, depth + 1, out);
                }
            }
            NodeData::Text(text) => {
                let _ = writeln!(out, "{indent}\"{text}\"");
            }
            NodeData::Comment(comment) => {
                let _ = writeln!(out, "{indent}<!-- {comment} -->");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dom_arena_operations() {
        let mut doc = Document::new();
        let html = doc.create_element("html", vec![]);
        let body = doc.create_element("body", vec![]);
        let p = doc.create_element(
            "p",
            vec![Attribute {
                name: "class".into(),
                value: "intro".into(),
            }],
        );
        doc.append_child(doc.root, html);
        doc.append_child(html, body);
        doc.append_child(body, p);
        doc.append_text(p, "Bonjour ");
        doc.append_text(p, "Scarlet");

        assert_eq!(doc.get(p).get_attribute("class"), Some("intro"));
        let printed = doc.pretty_print();
        assert!(printed.contains("<p class=\"intro\">"));
        assert!(printed.contains("\"Bonjour Scarlet\""));
    }
}
