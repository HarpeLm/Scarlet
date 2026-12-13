use std::borrow::Cow;
use std::fmt::Write;

/// Identifiant léger d'un nœud dans l'arène DOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub usize);

/// Plage d'octets dans `Document::text_arena` (évite 1 allocation `String` par nœud texte).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSpan {
    pub start: usize,
    pub len: usize,
}

/// Mode de compatibilité du document déterminé par le DOCTYPE.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuirksMode {
    #[default]
    NoQuirks,
    Quirks,
    LimitedQuirks,
}

/// Espace de noms d'un élément DOM (HTML, SVG ou MathML).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Namespace {
    #[default]
    Html,
    Svg,
    MathMl,
}

/// Attribut HTML (`nom="valeur"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub name: Cow<'static, str>,
    pub value: String,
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
        tag_name: Cow<'static, str>,
        namespace: Namespace,
        attributes: Vec<Attribute>,
    },
    Text(TextSpan),
    Comment(String),
}

/// Nœud stocké dans l'arène du `Document` avec liste chaînée intrusive (zéro `Vec` par nœud).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
    pub prev_sibling: Option<NodeId>,
    pub next_sibling: Option<NodeId>,
    pub data: NodeData,
}

impl Node {
    /// Retourne le nom de balise si le nœud est un élément.
    #[inline]
    pub fn tag_name(&self) -> Option<&str> {
        match &self.data {
            NodeData::Element { tag_name, .. } => Some(tag_name.as_ref()),
            _ => None,
        }
    }

    /// Retourne l'espace de noms si le nœud est un élément.
    #[inline]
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

/// Itérateur sur les enfants directs d'un nœud via les pointeurs intrusifs.
pub struct ChildrenIter<'a> {
    doc: &'a Document,
    curr: Option<NodeId>,
}

impl<'a> Iterator for ChildrenIter<'a> {
    type Item = NodeId;

    #[inline]
    fn next(&mut self) -> Option<NodeId> {
        let id = self.curr?;
        self.curr = self.doc.nodes[id.0].next_sibling;
        Some(id)
    }
}

/// Arbre DOM complet basé sur une arène plate (`Vec<Node>`) + pool de texte (`text_arena`).
#[derive(Debug, Clone)]
pub struct Document {
    nodes: Vec<Node>,
    text_arena: String,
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
        Self::with_capacity(16)
    }

    /// Crée un nouveau `Document` en pré-allouant l'arène de nœuds et le pool de texte.
    pub fn with_capacity(capacity: usize) -> Self {
        let root = NodeId(0);
        let root_node = Node {
            id: root,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            data: NodeData::Document,
        };
        let mut nodes = Vec::with_capacity(capacity.max(1));
        nodes.push(root_node);
        Self {
            nodes,
            text_arena: String::with_capacity(capacity.saturating_mul(16).min(1_048_576)),
            root,
            quirks_mode: QuirksMode::NoQuirks,
        }
    }

    /// Alloue un nouveau nœud dans l'arène sans l'attacher.
    #[inline]
    pub fn create_node(&mut self, data: NodeData) -> NodeId {
        let id = NodeId(self.nodes.len());
        self.nodes.push(Node {
            id,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
            data,
        });
        id
    }

    /// Crée un nœud `Element` dans l'espace de noms HTML.
    #[inline]
    pub fn create_element(&mut self, tag_name: &str, attributes: Vec<Attribute>) -> NodeId {
        self.create_element_ns(tag_name, Namespace::Html, attributes)
    }

    /// Crée un nœud `Element` dans un espace de noms donné (`Html`, `Svg`, `MathMl`).
    #[inline]
    pub fn create_element_ns(
        &mut self,
        tag_name: &str,
        namespace: Namespace,
        attributes: Vec<Attribute>,
    ) -> NodeId {
        self.create_node(NodeData::Element {
            tag_name: intern_tag_name(tag_name),
            namespace,
            attributes,
        })
    }

    /// Crée un nœud `Text` stocké dans `text_arena`.
    #[inline]
    pub fn create_text(&mut self, text: &str) -> NodeId {
        let start = self.text_arena.len();
        self.text_arena.push_str(text);
        let span = TextSpan {
            start,
            len: text.len(),
        };
        self.create_node(NodeData::Text(span))
    }

    /// Crée un nœud `Comment`.
    pub fn create_comment(&mut self, comment: impl Into<String>) -> NodeId {
        self.create_node(NodeData::Comment(comment.into()))
    }

    /// Accède à un nœud en lecture.
    #[inline]
    pub fn get(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }

    /// Accède à un nœud en écriture.
    #[inline]
    pub fn get_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.0]
    }

    /// Retourne le texte d'un nœud `Text`.
    #[inline]
    pub fn node_text(&self, id: NodeId) -> Option<&str> {
        match self.nodes[id.0].data {
            NodeData::Text(span) => Some(&self.text_arena[span.start..span.start + span.len]),
            _ => None,
        }
    }

    /// Retourne la tranche texte correspondant à un `TextSpan`.
    #[inline]
    pub fn text_slice(&self, span: TextSpan) -> &str {
        &self.text_arena[span.start..span.start + span.len]
    }

    /// Itère sur les enfants directs d'un nœud en O(1) mémoire.
    #[inline]
    pub fn children(&self, parent: NodeId) -> ChildrenIter<'_> {
        ChildrenIter {
            doc: self,
            curr: self.nodes[parent.0].first_child,
        }
    }

    /// Premier enfant de `parent`.
    #[inline]
    pub fn first_child(&self, parent: NodeId) -> Option<NodeId> {
        self.nodes[parent.0].first_child
    }

    /// Nombre total de nœuds alloués dans l'arène.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Retourne `true` si le document ne contient que la racine.
    pub fn is_empty(&self) -> bool {
        self.nodes.len() <= 1
    }

    /// Attache `child` à la fin des enfants de `parent` en O(1).
    #[inline]
    pub fn append_child(&mut self, parent: NodeId, child: NodeId) {
        if self.nodes[child.0].parent.is_some() {
            self.detach(child);
        }
        let prev_last = self.nodes[parent.0].last_child;
        self.nodes[child.0].parent = Some(parent);
        self.nodes[child.0].prev_sibling = prev_last;
        self.nodes[child.0].next_sibling = None;

        if let Some(last) = prev_last {
            self.nodes[last.0].next_sibling = Some(child);
        } else {
            self.nodes[parent.0].first_child = Some(child);
        }
        self.nodes[parent.0].last_child = Some(child);
    }

    /// Insère `new_child` juste avant `reference_child` sous `parent` en O(1).
    pub fn insert_before(&mut self, parent: NodeId, new_child: NodeId, reference_child: NodeId) {
        if self.nodes[reference_child.0].parent != Some(parent) {
            self.append_child(parent, new_child);
            return;
        }
        if self.nodes[new_child.0].parent.is_some() {
            self.detach(new_child);
        }
        let prev = self.nodes[reference_child.0].prev_sibling;
        self.nodes[new_child.0].parent = Some(parent);
        self.nodes[new_child.0].prev_sibling = prev;
        self.nodes[new_child.0].next_sibling = Some(reference_child);
        self.nodes[reference_child.0].prev_sibling = Some(new_child);

        if let Some(p) = prev {
            self.nodes[p.0].next_sibling = Some(new_child);
        } else {
            self.nodes[parent.0].first_child = Some(new_child);
        }
    }

    /// Détache `child` de son parent actuel en O(1).
    pub fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        if self.nodes[child.0].parent == Some(parent) {
            self.detach(child);
        }
    }

    /// Supprime tous les enfants d'un nœud.
    pub fn clear_children(&mut self, parent: NodeId) {
        let mut curr = self.nodes[parent.0].first_child.take();
        self.nodes[parent.0].last_child = None;
        while let Some(child) = curr {
            let next = self.nodes[child.0].next_sibling.take();
            self.nodes[child.0].prev_sibling = None;
            self.nodes[child.0].parent = None;
            curr = next;
        }
    }

    /// Clone récursivement tous les enfants de `src` dans `dst_parent`.
    pub fn clone_children_into(&mut self, src: NodeId, dst_parent: NodeId) {
        let mut curr = self.nodes[src.0].first_child;
        while let Some(child) = curr {
            let next = self.nodes[child.0].next_sibling;
            let cloned_data = self.nodes[child.0].data.clone();
            let cloned_id = self.create_node(cloned_data);
            self.append_child(dst_parent, cloned_id);
            self.clone_children_into(child, cloned_id);
            curr = next;
        }
    }

    #[inline]
    fn detach(&mut self, child: NodeId) {
        let Some(parent) = self.nodes[child.0].parent.take() else {
            return;
        };
        let prev = self.nodes[child.0].prev_sibling.take();
        let next = self.nodes[child.0].next_sibling.take();

        if let Some(p) = prev {
            self.nodes[p.0].next_sibling = next;
        } else {
            self.nodes[parent.0].first_child = next;
        }

        if let Some(n) = next {
            self.nodes[n.0].prev_sibling = prev;
        } else {
            self.nodes[parent.0].last_child = prev;
        }
    }

    /// Ajoute du texte au dernier enfant de `parent` s'il s'agit déjà d'un nœud `Text`,
    /// sinon crée un nouveau nœud `Text`.
    #[inline]
    pub fn append_text(&mut self, parent: NodeId, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(last_child) = self.nodes[parent.0].last_child
            && self.append_to_existing_text_node(last_child, text)
        {
            return;
        }
        let text_id = self.create_text(text);
        self.append_child(parent, text_id);
    }

    /// Ajoute du texte juste avant `ref_child` (utilisé pour le *Foster Parenting*).
    pub fn insert_text_before(&mut self, parent: NodeId, ref_child: NodeId, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(prev) = self.nodes[ref_child.0].prev_sibling
            && self.append_to_existing_text_node(prev, text)
        {
            return;
        }
        let text_id = self.create_text(text);
        self.insert_before(parent, text_id, ref_child);
    }

    #[inline]
    fn append_to_existing_text_node(&mut self, node_id: NodeId, text: &str) -> bool {
        let NodeData::Text(mut span) = self.nodes[node_id.0].data else {
            return false;
        };
        if span.start + span.len == self.text_arena.len() {
            self.text_arena.push_str(text);
            span.len += text.len();
        } else {
            let new_start = self.text_arena.len();
            self.text_arena.reserve(span.len + text.len());
            // Copier l'ancien texte puis le nouveau à la fin du pool.
            let old_range = span.start..span.start + span.len;
            let old_copy = self.text_arena[old_range].to_string();
            self.text_arena.push_str(&old_copy);
            self.text_arena.push_str(text);
            span = TextSpan {
                start: new_start,
                len: span.len + text.len(),
            };
        }
        self.nodes[node_id.0].data = NodeData::Text(span);
        true
    }

    /// Sérialise l'arbre DOM sous forme lisible (style `html5lib-tests`).
    pub fn pretty_print(&self) -> String {
        let mut out = String::new();
        for child in self.children(self.root) {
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
                for child in self.children(id) {
                    self.write_node(child, depth + 1, out);
                }
            }
            NodeData::Text(span) => {
                let text = self.text_slice(*span);
                let _ = writeln!(out, "{indent}\"{text}\"");
            }
            NodeData::Comment(comment) => {
                let _ = writeln!(out, "{indent}<!-- {comment} -->");
            }
        }
    }
}

/// Interne les balises HTML/SVG courantes en `&'static str` pour éviter toute allocation sur le tas.
#[inline]
pub fn intern_tag_name(name: &str) -> Cow<'static, str> {
    let static_name: Option<&'static str> = match name {
        "a" => Some("a"),
        "abbr" => Some("abbr"),
        "address" => Some("address"),
        "area" => Some("area"),
        "article" => Some("article"),
        "aside" => Some("aside"),
        "audio" => Some("audio"),
        "b" => Some("b"),
        "base" => Some("base"),
        "blockquote" => Some("blockquote"),
        "body" => Some("body"),
        "br" => Some("br"),
        "button" => Some("button"),
        "canvas" => Some("canvas"),
        "caption" => Some("caption"),
        "circle" => Some("circle"),
        "code" => Some("code"),
        "col" => Some("col"),
        "colgroup" => Some("colgroup"),
        "dd" => Some("dd"),
        "del" => Some("del"),
        "details" => Some("details"),
        "dialog" => Some("dialog"),
        "div" => Some("div"),
        "dl" => Some("dl"),
        "dt" => Some("dt"),
        "em" => Some("em"),
        "embed" => Some("embed"),
        "fieldset" => Some("fieldset"),
        "figcaption" => Some("figcaption"),
        "figure" => Some("figure"),
        "footer" => Some("footer"),
        "foreignObject" => Some("foreignObject"),
        "form" => Some("form"),
        "g" => Some("g"),
        "h1" => Some("h1"),
        "h2" => Some("h2"),
        "h3" => Some("h3"),
        "h4" => Some("h4"),
        "h5" => Some("h5"),
        "h6" => Some("h6"),
        "head" => Some("head"),
        "header" => Some("header"),
        "hr" => Some("hr"),
        "html" => Some("html"),
        "i" => Some("i"),
        "iframe" => Some("iframe"),
        "img" => Some("img"),
        "input" => Some("input"),
        "ins" => Some("ins"),
        "label" => Some("label"),
        "legend" => Some("legend"),
        "li" => Some("li"),
        "link" => Some("link"),
        "main" => Some("main"),
        "math" => Some("math"),
        "menu" => Some("menu"),
        "meta" => Some("meta"),
        "nav" => Some("nav"),
        "noscript" => Some("noscript"),
        "object" => Some("object"),
        "ol" => Some("ol"),
        "optgroup" => Some("optgroup"),
        "option" => Some("option"),
        "p" => Some("p"),
        "path" => Some("path"),
        "picture" => Some("picture"),
        "pre" => Some("pre"),
        "rect" => Some("rect"),
        "ruby" => Some("ruby"),
        "s" => Some("s"),
        "script" => Some("script"),
        "search" => Some("search"),
        "section" => Some("section"),
        "select" => Some("select"),
        "small" => Some("small"),
        "source" => Some("source"),
        "span" => Some("span"),
        "strong" => Some("strong"),
        "style" => Some("style"),
        "sub" => Some("sub"),
        "summary" => Some("summary"),
        "sup" => Some("sup"),
        "svg" => Some("svg"),
        "table" => Some("table"),
        "tbody" => Some("tbody"),
        "td" => Some("td"),
        "template" => Some("template"),
        "textarea" => Some("textarea"),
        "tfoot" => Some("tfoot"),
        "th" => Some("th"),
        "thead" => Some("thead"),
        "time" => Some("time"),
        "title" => Some("title"),
        "tr" => Some("tr"),
        "track" => Some("track"),
        "u" => Some("u"),
        "ul" => Some("ul"),
        "video" => Some("video"),
        "wbr" => Some("wbr"),
        _ => None,
    };
    match static_name {
        Some(s) => Cow::Borrowed(s),
        None => Cow::Owned(name.to_string()),
    }
}

/// Interne les noms d'attributs HTML/SVG courants en `&'static str`.
#[inline]
pub fn intern_attr_name(name: &str) -> Cow<'static, str> {
    let static_name: Option<&'static str> = match name {
        "action" => Some("action"),
        "alt" => Some("alt"),
        "aria-hidden" => Some("aria-hidden"),
        "aria-label" => Some("aria-label"),
        "async" => Some("async"),
        "autocomplete" => Some("autocomplete"),
        "charset" => Some("charset"),
        "checked" => Some("checked"),
        "class" => Some("class"),
        "cols" => Some("cols"),
        "colspan" => Some("colspan"),
        "content" => Some("content"),
        "cx" => Some("cx"),
        "cy" => Some("cy"),
        "d" => Some("d"),
        "data-id" => Some("data-id"),
        "defer" => Some("defer"),
        "disabled" => Some("disabled"),
        "enctype" => Some("enctype"),
        "fill" => Some("fill"),
        "for" => Some("for"),
        "height" => Some("height"),
        "hidden" => Some("hidden"),
        "href" => Some("href"),
        "http-equiv" => Some("http-equiv"),
        "id" => Some("id"),
        "lang" => Some("lang"),
        "max" => Some("max"),
        "maxlength" => Some("maxlength"),
        "method" => Some("method"),
        "min" => Some("min"),
        "name" => Some("name"),
        "placeholder" => Some("placeholder"),
        "r" => Some("r"),
        "readonly" => Some("readonly"),
        "rel" => Some("rel"),
        "required" => Some("required"),
        "role" => Some("role"),
        "rows" => Some("rows"),
        "rowspan" => Some("rowspan"),
        "selected" => Some("selected"),
        "src" => Some("src"),
        "stroke" => Some("stroke"),
        "style" => Some("style"),
        "tabindex" => Some("tabindex"),
        "target" => Some("target"),
        "title" => Some("title"),
        "type" => Some("type"),
        "value" => Some("value"),
        "viewBox" => Some("viewBox"),
        "width" => Some("width"),
        "x" => Some("x"),
        "xmlns" => Some("xmlns"),
        "y" => Some("y"),
        _ => None,
    };
    match static_name {
        Some(s) => Cow::Borrowed(s),
        None => Cow::Owned(name.to_string()),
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
                name: intern_attr_name("class"),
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
