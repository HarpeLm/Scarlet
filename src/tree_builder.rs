use crate::dom::{Attribute, Document, Namespace, NodeData, NodeId, QuirksMode};
use crate::tokenizer::{ParseError, State as TokenizerState, Token, Tokenizer};

/// Modes d'insertion du Tree Builder HTML5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertionMode {
    Initial,
    BeforeHtml,
    BeforeHead,
    InHead,
    InHeadNoscript,
    AfterHead,
    InBody,
    Text,
    InTable,
    InTableText,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InSelect,
    InSelectInTable,
    InTemplate,
    AfterBody,
    InFrameset,
    AfterFrameset,
    AfterAfterBody,
    AfterAfterFrameset,
}

#[derive(Debug, Clone)]
enum FormattingEntry {
    Marker,
    Element {
        node_id: NodeId,
        tag_name: String,
        attributes: Vec<Attribute>,
    },
}

/// Constructeur d'arbre DOM HTML5 conforme aux règles d'insertion et de rattrapage d'erreurs.
pub struct TreeBuilder {
    pub document: Document,
    mode: InsertionMode,
    original_mode: InsertionMode,
    open_elements: Vec<NodeId>,
    active_formatting: Vec<FormattingEntry>,
    head_element: Option<NodeId>,
    form_element: Option<NodeId>,
    template_modes: Vec<InsertionMode>,
    pending_table_chars: String,
    foster_parenting: bool,
    frameset_ok: bool,
    ignore_next_lf: bool,
    is_fragment: bool,
    context_element: Option<NodeId>,
    pub errors: Vec<ParseError>,
}

impl TreeBuilder {
    /// Crée un `TreeBuilder` avec une capacité initiale estimée pour l'arène DOM.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            document: Document::with_capacity(capacity),
            mode: InsertionMode::Initial,
            original_mode: InsertionMode::Initial,
            open_elements: Vec::with_capacity(32),
            active_formatting: Vec::with_capacity(16),
            head_element: None,
            form_element: None,
            template_modes: Vec::new(),
            pending_table_chars: String::new(),
            foster_parenting: false,
            frameset_ok: true,
            ignore_next_lf: false,
            is_fragment: false,
            context_element: None,
            errors: Vec::new(),
        }
    }

    pub fn new() -> Self {
        Self::with_capacity(16)
    }

    /// Traite un token déjà émis (utile pour le mode streaming).
    pub fn feed_token(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        self.process_token(token, tokenizer);
    }

    /// Parse un document HTML complet et retourne le `Document` résultant.
    pub fn parse(input: &str) -> (Document, Vec<ParseError>) {
        let mut tokenizer = Tokenizer::new(input);
        let est_nodes = (input.len() / 24).clamp(16, 65_536);
        let mut builder = Self::with_capacity(est_nodes);

        loop {
            tokenizer.allow_cdata = builder
                .adjusted_current_node()
                .and_then(|id| builder.document.get(id).namespace())
                .is_some_and(|ns| ns != Namespace::Html);
            let token = tokenizer.next_token();
            let is_eof = token == Token::EndOfFile;
            builder.process_token(token, &mut tokenizer);
            if is_eof {
                break;
            }
        }

        let mut all_errors = tokenizer.errors;
        all_errors.extend(builder.errors);
        (builder.document, all_errors)
    }

    /// Parse un fragment HTML (équivalent `innerHTML`) dans un contexte donné.
    pub fn parse_fragment(
        context_tag: &str,
        context_ns: Namespace,
        input: &str,
    ) -> (Document, Vec<ParseError>) {
        let mut tokenizer = Tokenizer::new(input);
        let mut builder = Self::new();
        builder.is_fragment = true;

        if context_ns == Namespace::Html {
            match context_tag {
                "title" | "textarea" => tokenizer.set_state(TokenizerState::Rcdata),
                "style" | "xmp" | "iframe" | "noembed" | "noframes" => {
                    tokenizer.set_state(TokenizerState::Rawtext);
                }
                "script" => tokenizer.set_state(TokenizerState::ScriptData),
                "plaintext" => tokenizer.set_state(TokenizerState::Plaintext),
                _ => {}
            }
        }

        let html_id = builder.document.create_element("html", vec![]);
        builder
            .document
            .append_child(builder.document.root, html_id);
        builder.open_elements.push(html_id);

        if context_tag == "template" && context_ns == Namespace::Html {
            builder.template_modes.push(InsertionMode::InTemplate);
        }

        let ctx_id = builder
            .document
            .create_element_ns(context_tag, context_ns, vec![]);
        builder.context_element = Some(ctx_id);
        builder.reset_insertion_mode();

        loop {
            tokenizer.allow_cdata = builder
                .adjusted_current_node()
                .and_then(|id| builder.document.get(id).namespace())
                .is_some_and(|ns| ns != Namespace::Html);
            let token = tokenizer.next_token();
            let is_eof = token == Token::EndOfFile;
            builder.process_token(token, &mut tokenizer);
            if is_eof {
                break;
            }
        }

        let mut all_errors = tokenizer.errors;
        all_errors.extend(builder.errors);
        (builder.document, all_errors)
    }

    fn current_node(&self) -> Option<NodeId> {
        self.open_elements.last().copied()
    }

    fn current_tag_name(&self) -> Option<&str> {
        self.current_node()
            .and_then(|id| self.document.get(id).tag_name())
    }

    fn insert_target(&self) -> NodeId {
        self.current_node().unwrap_or(self.document.root)
    }

    /// Retourne `(parent, Option<before_child>)` en tenant compte du *Foster Parenting*.
    fn appropriate_insertion_place(&self) -> (NodeId, Option<NodeId>) {
        let target = self.insert_target();
        self.appropriate_insertion_place_for(target)
    }

    fn appropriate_insertion_place_for(&self, target: NodeId) -> (NodeId, Option<NodeId>) {
        if self.foster_parenting
            && matches!(
                self.document.get(target).tag_name(),
                Some("table" | "tbody" | "tfoot" | "thead" | "tr")
            )
        {
            let last_template = self
                .open_elements
                .iter()
                .rposition(|&id| self.document.get(id).tag_name() == Some("template"));
            let last_table = self
                .open_elements
                .iter()
                .rposition(|&id| self.document.get(id).tag_name() == Some("table"));

            if let Some(tpl_idx) = last_template
                && last_table.is_none_or(|tbl_idx| tpl_idx > tbl_idx)
            {
                return (self.open_elements[tpl_idx], None);
            }

            if let Some(tbl_idx) = last_table {
                let table_id = self.open_elements[tbl_idx];
                if let Some(table_parent) = self.document.get(table_id).parent {
                    return (table_parent, Some(table_id));
                }
                if tbl_idx > 0 {
                    return (self.open_elements[tbl_idx - 1], None);
                }
            }
        }
        (target, None)
    }

    fn attach_node(&mut self, child: NodeId) {
        let (parent, before) = self.appropriate_insertion_place();
        match before {
            Some(ref_child) => self.document.insert_before(parent, child, ref_child),
            None => self.document.append_child(parent, child),
        }
    }

    fn insert_element(&mut self, tag_name: &str, attributes: Vec<Attribute>) -> NodeId {
        self.insert_element_ns(tag_name, Namespace::Html, attributes)
    }

    fn insert_element_ns(
        &mut self,
        tag_name: &str,
        namespace: Namespace,
        attributes: Vec<Attribute>,
    ) -> NodeId {
        let id = self
            .document
            .create_element_ns(tag_name, namespace, attributes);
        self.attach_node(id);
        self.open_elements.push(id);
        id
    }

    fn insert_text(&mut self, c: char) {
        let mut buf = [0u8; 4];
        let s = c.encode_utf8(&mut buf);
        self.insert_text_str(s);
    }

    fn insert_text_str(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let (parent, before) = self.appropriate_insertion_place();
        if let Some(ref_child) = before {
            // Foster-parented text: fusionner avec le nœud Text juste avant `ref_child` si possible.
            let children = &self.document.get(parent).children;
            if let Some(pos) = children.iter().position(|&id| id == ref_child)
                && pos > 0
            {
                let prev_id = children[pos - 1];
                if let NodeData::Text(existing) = &mut self.document.get_mut(prev_id).data {
                    existing.push_str(s);
                    return;
                }
            }
            let text_id = self.document.create_text(s);
            self.document.insert_before(parent, text_id, ref_child);
        } else {
            self.document.append_text(parent, s);
        }
    }

    fn insert_comment(&mut self, text: String, target: Option<NodeId>) {
        let id = self.document.create_comment(text);
        match target {
            Some(parent) => self.document.append_child(parent, id),
            None => self.attach_node(id),
        }
    }

    fn has_in_scope(&self, target_tag: &str, scope_tags: &[&str], stop_at_foreign: bool) -> bool {
        for &id in self.open_elements.iter().rev() {
            let node = self.document.get(id);
            match node.namespace() {
                Some(Namespace::Html) => {
                    if let Some(tag) = node.tag_name() {
                        if tag == target_tag {
                            return true;
                        }
                        if scope_tags.contains(&tag) {
                            return false;
                        }
                    }
                }
                Some(Namespace::MathMl) if stop_at_foreign => {
                    if matches!(
                        node.tag_name(),
                        Some("mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml")
                    ) {
                        return false;
                    }
                }
                Some(Namespace::Svg) if stop_at_foreign => {
                    if matches!(node.tag_name(), Some("foreignObject" | "desc" | "title")) {
                        return false;
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn has_in_default_scope(&self, target_tag: &str) -> bool {
        self.has_in_scope(
            target_tag,
            &[
                "applet", "caption", "html", "table", "td", "th", "marquee", "object", "template",
            ],
            true,
        )
    }

    fn has_in_button_scope(&self, target_tag: &str) -> bool {
        self.has_in_scope(
            target_tag,
            &[
                "applet", "caption", "html", "table", "td", "th", "marquee", "object", "template",
                "button",
            ],
            true,
        )
    }

    fn has_in_list_item_scope(&self, target_tag: &str) -> bool {
        self.has_in_scope(
            target_tag,
            &[
                "applet", "caption", "html", "table", "td", "th", "marquee", "object", "template",
                "ol", "ul",
            ],
            true,
        )
    }

    fn has_in_select_scope(&self, target_tag: &str) -> bool {
        for &id in self.open_elements.iter().rev() {
            let node = self.document.get(id);
            if node.namespace() == Some(Namespace::Html)
                && let Some(tag) = node.tag_name()
            {
                if tag == target_tag {
                    return true;
                }
                if !matches!(tag, "optgroup" | "option") {
                    return false;
                }
            }
        }
        false
    }

    fn has_in_table_scope(&self, target_tag: &str) -> bool {
        self.has_in_scope(target_tag, &["html", "table", "template"], false)
    }

    fn pop_until(&mut self, tag_name: &str) {
        while let Some(id) = self.open_elements.pop() {
            let node = self.document.get(id);
            if node.namespace() == Some(Namespace::Html) && node.tag_name() == Some(tag_name) {
                break;
            }
        }
    }

    fn generate_implied_end_tags(&mut self, except: Option<&str>) {
        while let Some(tag) = self.current_tag_name() {
            if Some(tag) != except && is_implied_end_tag(tag) {
                self.open_elements.pop();
            } else {
                break;
            }
        }
    }

    fn close_p_element(&mut self) {
        if self.has_in_button_scope("p") {
            self.generate_implied_end_tags(Some("p"));
            self.pop_until("p");
        }
    }

    fn reconstruct_active_formatting(&mut self) {
        if self.active_formatting.is_empty() {
            return;
        }
        let last_is_marker_or_open = match self.active_formatting.last() {
            Some(FormattingEntry::Marker) => true,
            Some(FormattingEntry::Element { node_id, .. }) => self.open_elements.contains(node_id),
            None => true,
        };
        if last_is_marker_or_open {
            return;
        }

        let mut idx = self.active_formatting.len() - 1;
        loop {
            if idx == 0 {
                break;
            }
            idx -= 1;
            match &self.active_formatting[idx] {
                FormattingEntry::Marker => {
                    idx += 1;
                    break;
                }
                FormattingEntry::Element { node_id, .. }
                    if self.open_elements.contains(node_id) =>
                {
                    idx += 1;
                    break;
                }
                _ => {}
            }
        }

        while idx < self.active_formatting.len() {
            if let FormattingEntry::Element {
                tag_name,
                attributes,
                ..
            } = self.active_formatting[idx].clone()
            {
                let new_id = self.insert_element(&tag_name, attributes.clone());
                self.active_formatting[idx] = FormattingEntry::Element {
                    node_id: new_id,
                    tag_name,
                    attributes,
                };
            }
            idx += 1;
        }
    }

    fn push_active_formatting(
        &mut self,
        node_id: NodeId,
        tag_name: &str,
        attributes: Vec<Attribute>,
    ) {
        // Clause de l'arche de Noé : au plus 3 éléments identiques entre deux marqueurs.
        let mut count = 0usize;
        let mut earliest_match = None;
        for (idx, entry) in self.active_formatting.iter().enumerate().rev() {
            match entry {
                FormattingEntry::Marker => break,
                FormattingEntry::Element {
                    tag_name: e_tag,
                    attributes: e_attrs,
                    ..
                } if e_tag == tag_name && e_attrs == &attributes => {
                    count += 1;
                    earliest_match = Some(idx);
                }
                _ => {}
            }
        }
        if count >= 3
            && let Some(idx) = earliest_match
        {
            self.active_formatting.remove(idx);
        }
        self.active_formatting.push(FormattingEntry::Element {
            node_id,
            tag_name: tag_name.to_string(),
            attributes,
        });
    }

    fn run_adoption_agency(&mut self, subject: &str) {
        for _ in 0..8 {
            let fmt_pos = self
                .active_formatting
                .iter()
                .rposition(|entry| match entry {
                    FormattingEntry::Marker => false,
                    FormattingEntry::Element { tag_name, .. } => tag_name == subject,
                });
            let Some(fmt_idx) = fmt_pos else {
                self.any_other_end_tag(subject);
                return;
            };

            let fmt_node = match &self.active_formatting[fmt_idx] {
                FormattingEntry::Element { node_id, .. } => *node_id,
                FormattingEntry::Marker => return,
            };

            let Some(stack_idx) = self.open_elements.iter().position(|&id| id == fmt_node) else {
                self.active_formatting.remove(fmt_idx);
                return;
            };

            if !self.has_in_default_scope(subject) {
                return;
            }

            let furthest_idx = self.open_elements[stack_idx + 1..]
                .iter()
                .position(|&id| is_special_node(&self.document, id))
                .map(|rel| stack_idx + 1 + rel);

            let Some(furthest_block_idx) = furthest_idx else {
                while let Some(popped) = self.open_elements.pop() {
                    if popped == fmt_node {
                        break;
                    }
                }
                self.active_formatting.remove(fmt_idx);
                return;
            };

            let common_ancestor = self.open_elements[stack_idx - 1];
            let furthest_block = self.open_elements[furthest_block_idx];

            let mut node_idx = furthest_block_idx;
            let mut last_node = furthest_block;
            let mut bookmark = fmt_idx;

            let mut inner_counter = 0usize;
            loop {
                inner_counter += 1;
                if node_idx == 0 {
                    break;
                }
                node_idx -= 1;
                let node = self.open_elements[node_idx];
                if node == fmt_node {
                    break;
                }
                let active_pos = self.active_formatting.iter().position(|e| match e {
                    FormattingEntry::Element { node_id, .. } => *node_id == node,
                    FormattingEntry::Marker => false,
                });
                if inner_counter > 3
                    && let Some(a_idx) = active_pos
                {
                    self.active_formatting.remove(a_idx);
                    self.open_elements.remove(node_idx);
                    continue;
                }
                let Some(a_idx) = active_pos else {
                    self.open_elements.remove(node_idx);
                    continue;
                };

                let (tag_name, attributes) = match &self.active_formatting[a_idx] {
                    FormattingEntry::Element {
                        tag_name,
                        attributes,
                        ..
                    } => (tag_name.clone(), attributes.clone()),
                    FormattingEntry::Marker => continue,
                };

                let new_elem = self.document.create_element(&tag_name, attributes.clone());
                self.active_formatting[a_idx] = FormattingEntry::Element {
                    node_id: new_elem,
                    tag_name,
                    attributes,
                };
                self.open_elements[node_idx] = new_elem;

                if last_node == furthest_block {
                    bookmark = a_idx + 1;
                }
                self.document.append_child(new_elem, last_node);
                last_node = new_elem;
            }

            let was_foster = self.foster_parenting;
            self.foster_parenting = matches!(
                self.document.get(common_ancestor).tag_name(),
                Some("table" | "tbody" | "tfoot" | "thead" | "tr")
            );
            let (ca_parent, ca_before) = self.appropriate_insertion_place_for(common_ancestor);
            match ca_before {
                Some(ref_child) => self.document.insert_before(ca_parent, last_node, ref_child),
                None => self.document.append_child(ca_parent, last_node),
            }
            self.foster_parenting = was_foster;

            let (subj_tag, subj_attrs) = match &self.active_formatting[fmt_idx] {
                FormattingEntry::Element {
                    tag_name,
                    attributes,
                    ..
                } => (tag_name.clone(), attributes.clone()),
                FormattingEntry::Marker => return,
            };

            let new_fmt = self.document.create_element(&subj_tag, subj_attrs.clone());
            let children_to_move: Vec<NodeId> = self.document.get(furthest_block).children.clone();
            for child in children_to_move {
                self.document.append_child(new_fmt, child);
            }
            self.document.append_child(furthest_block, new_fmt);

            self.active_formatting.remove(fmt_idx);
            let insert_at = bookmark.min(self.active_formatting.len());
            self.active_formatting.insert(
                insert_at,
                FormattingEntry::Element {
                    node_id: new_fmt,
                    tag_name: subj_tag,
                    attributes: subj_attrs,
                },
            );

            self.open_elements.retain(|&id| id != fmt_node);
            if let Some(fb_pos) = self
                .open_elements
                .iter()
                .position(|&id| id == furthest_block)
            {
                self.open_elements.insert(fb_pos + 1, new_fmt);
            }
        }
    }

    fn any_other_end_tag(&mut self, name: &str) {
        let mut idx = self.open_elements.len();
        while idx > 0 {
            idx -= 1;
            let node_id = self.open_elements[idx];
            let Some(tag) = self.document.get(node_id).tag_name() else {
                continue;
            };
            if tag == name {
                self.generate_implied_end_tags(Some(name));
                self.open_elements.truncate(idx);
                break;
            }
            if is_special_node(&self.document, node_id) {
                break;
            }
        }
    }

    fn reset_insertion_mode(&mut self) {
        for (idx, &node_id) in self.open_elements.iter().enumerate().rev() {
            let last = idx == 0;
            let effective_id = if last && self.is_fragment {
                self.context_element.unwrap_or(node_id)
            } else {
                node_id
            };
            let Some(tag) = self.document.get(effective_id).tag_name() else {
                continue;
            };
            if self.document.get(effective_id).namespace() != Some(Namespace::Html) {
                if last {
                    self.mode = InsertionMode::InBody;
                    return;
                }
                continue;
            }
            match tag {
                "select" => {
                    for &anc in self.open_elements[..idx].iter().rev() {
                        match self.document.get(anc).tag_name() {
                            Some("template") => break,
                            Some("table") => {
                                self.mode = InsertionMode::InSelectInTable;
                                return;
                            }
                            _ => {}
                        }
                    }
                    self.mode = InsertionMode::InSelect;
                    return;
                }
                "td" | "th" if !last => {
                    self.mode = InsertionMode::InCell;
                    return;
                }
                "tr" => {
                    self.mode = InsertionMode::InRow;
                    return;
                }
                "tbody" | "thead" | "tfoot" => {
                    self.mode = InsertionMode::InTableBody;
                    return;
                }
                "caption" => {
                    self.mode = InsertionMode::InCaption;
                    return;
                }
                "colgroup" => {
                    self.mode = InsertionMode::InColumnGroup;
                    return;
                }
                "table" => {
                    self.mode = InsertionMode::InTable;
                    return;
                }
                "template" => {
                    if let Some(&tpl_mode) = self.template_modes.last() {
                        self.mode = tpl_mode;
                        return;
                    }
                }
                "head" if !last => {
                    self.mode = InsertionMode::InHead;
                    return;
                }
                "body" => {
                    self.mode = InsertionMode::InBody;
                    return;
                }
                "frameset" => {
                    self.mode = InsertionMode::InFrameset;
                    return;
                }
                "html" => {
                    self.mode = if self.head_element.is_none() {
                        InsertionMode::BeforeHead
                    } else {
                        InsertionMode::AfterHead
                    };
                    return;
                }
                _ if last => {
                    self.mode = InsertionMode::InBody;
                    return;
                }
                _ => {}
            }
        }
        self.mode = InsertionMode::InBody;
    }

    /// Retourne l'espace de noms du nœud courant ajusté.
    pub fn adjusted_current_node_ns(&self) -> Option<Namespace> {
        self.adjusted_current_node()
            .and_then(|id| self.document.get(id).namespace())
    }

    fn adjusted_current_node(&self) -> Option<NodeId> {
        if self.is_fragment && self.open_elements.len() == 1 {
            self.context_element
        } else {
            self.current_node()
        }
    }

    fn is_mathml_text_integration_point(&self, id: NodeId) -> bool {
        let node = self.document.get(id);
        node.namespace() == Some(Namespace::MathMl)
            && matches!(node.tag_name(), Some("mi" | "mo" | "mn" | "ms" | "mtext"))
    }

    fn is_html_integration_point(&self, id: NodeId) -> bool {
        let node = self.document.get(id);
        match node.namespace() {
            Some(Namespace::Svg) => {
                matches!(node.tag_name(), Some("foreignObject" | "desc" | "title"))
            }
            Some(Namespace::MathMl) if node.tag_name() == Some("annotation-xml") => {
                node.get_attribute("encoding").is_some_and(|enc| {
                    enc.eq_ignore_ascii_case("text/html")
                        || enc.eq_ignore_ascii_case("application/xhtml+xml")
                })
            }
            _ => false,
        }
    }

    fn should_use_foreign_content(&self, token: &Token) -> bool {
        let Some(adj) = self.adjusted_current_node() else {
            return false;
        };
        let Some(ns) = self.document.get(adj).namespace() else {
            return false;
        };
        if ns == Namespace::Html {
            return false;
        }
        if self.is_mathml_text_integration_point(adj) {
            if matches!(token, Token::Character(_) | Token::CharactersRange(_, _)) {
                return false;
            }
            if let Token::StartTag { name, .. } = token
                && !matches!(name.as_str(), "mglyph" | "malignmark")
            {
                return false;
            }
        }
        if ns == Namespace::MathMl
            && self.document.get(adj).tag_name() == Some("annotation-xml")
            && matches!(token, Token::StartTag { name, .. } if name == "svg")
        {
            return false;
        }
        if self.is_html_integration_point(adj)
            && matches!(
                token,
                Token::StartTag { .. } | Token::Character(_) | Token::CharactersRange(_, _)
            )
        {
            return false;
        }
        !matches!(token, Token::EndOfFile)
    }

    fn handle_foreign_content(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character('\0') => self.insert_text('\u{FFFD}'),
            Token::Character(c) => {
                if !is_whitespace(c) {
                    self.frameset_ok = false;
                }
                self.insert_text(c);
            }
            Token::CharactersRange(start, end) => {
                let s = tokenizer.slice(start, end);
                if s.bytes().any(|b| !matches!(b, b'\t' | b'\n' | 0x0C | b' ')) {
                    self.frameset_ok = false;
                }
                self.insert_text_str(s);
            }
            Token::Comment(text) => self.insert_comment(text, None),
            Token::Doctype { .. } => {}
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if is_foreign_breakout_tag(name)
                || (name == "font"
                    && attributes
                        .iter()
                        .any(|a| matches!(a.name.as_ref(), "color" | "face" | "size"))) =>
            {
                while let Some(id) = self.current_node() {
                    if self.document.get(id).namespace() == Some(Namespace::Html)
                        || self.is_html_integration_point(id)
                        || self.is_mathml_text_integration_point(id)
                    {
                        break;
                    }
                    self.open_elements.pop();
                }
                self.process_token_as_html(token, tokenizer);
            }
            Token::StartTag {
                name,
                mut attributes,
                self_closing,
            } => {
                let ns = self
                    .adjusted_current_node()
                    .and_then(|id| self.document.get(id).namespace())
                    .unwrap_or(Namespace::Svg);
                let adjusted_name = if ns == Namespace::Svg {
                    adjust_svg_tag_name(&name)
                } else {
                    name
                };
                if ns == Namespace::Svg {
                    adjust_svg_attributes(&mut attributes);
                } else {
                    adjust_mathml_attributes(&mut attributes);
                }
                self.insert_element_ns(&adjusted_name, ns, attributes);
                if self_closing {
                    self.open_elements.pop();
                }
            }
            Token::EndTag { ref name, .. } if matches!(name.as_str(), "br" | "p") => {
                while let Some(id) = self.current_node() {
                    if self.document.get(id).namespace() == Some(Namespace::Html)
                        || self.is_html_integration_point(id)
                        || self.is_mathml_text_integration_point(id)
                    {
                        break;
                    }
                    self.open_elements.pop();
                }
                self.process_token_as_html(token, tokenizer);
            }
            Token::EndTag { ref name, .. } => {
                if self
                    .current_tag_name()
                    .is_some_and(|t| !t.eq_ignore_ascii_case(name))
                {
                    // Parse error
                }
                let mut idx = self.open_elements.len();
                while idx > 0 {
                    idx -= 1;
                    let id = self.open_elements[idx];
                    if idx == 0 {
                        break;
                    }
                    let node = self.document.get(id);
                    if node.namespace() == Some(Namespace::Html) {
                        self.process_token_as_html(token, tokenizer);
                        return;
                    }
                    if node
                        .tag_name()
                        .is_some_and(|t| t.eq_ignore_ascii_case(name))
                    {
                        self.open_elements.truncate(idx);
                        return;
                    }
                }
            }
            Token::EndOfFile => {}
        }
    }

    fn process_token(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        if self.should_use_foreign_content(&token) {
            self.handle_foreign_content(token, tokenizer);
            return;
        }
        self.process_token_as_html(token, tokenizer);
    }

    fn process_token_as_html(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        if let Token::CharactersRange(start, end) = token
            && !matches!(
                self.mode,
                InsertionMode::InBody
                    | InsertionMode::Text
                    | InsertionMode::InTableText
                    | InsertionMode::InSelect
                    | InsertionMode::InSelectInTable
                    | InsertionMode::InTemplate
                    | InsertionMode::InCaption
                    | InsertionMode::InCell
            )
        {
            let s = tokenizer.slice(start, end).to_string();
            for c in s.chars() {
                self.process_token_as_html(Token::Character(c), tokenizer);
            }
            return;
        }
        match self.mode {
            InsertionMode::Initial => self.handle_initial(token, tokenizer),
            InsertionMode::BeforeHtml => self.handle_before_html(token, tokenizer),
            InsertionMode::BeforeHead => self.handle_before_head(token, tokenizer),
            InsertionMode::InHead => self.handle_in_head(token, tokenizer),
            InsertionMode::InHeadNoscript => self.handle_in_head_noscript(token, tokenizer),
            InsertionMode::AfterHead => self.handle_after_head(token, tokenizer),
            InsertionMode::InBody => self.handle_in_body(token, tokenizer),
            InsertionMode::Text => self.handle_text(token, tokenizer),
            InsertionMode::InTable => self.handle_in_table(token, tokenizer),
            InsertionMode::InTableText => self.handle_in_table_text(token, tokenizer),
            InsertionMode::InCaption => self.handle_in_caption(token, tokenizer),
            InsertionMode::InColumnGroup => self.handle_in_column_group(token, tokenizer),
            InsertionMode::InTableBody => self.handle_in_table_body(token, tokenizer),
            InsertionMode::InRow => self.handle_in_row(token, tokenizer),
            InsertionMode::InCell => self.handle_in_cell(token, tokenizer),
            InsertionMode::InSelect => self.handle_in_select(token, tokenizer),
            InsertionMode::InSelectInTable => self.handle_in_select_in_table(token, tokenizer),
            InsertionMode::InTemplate => self.handle_in_template(token, tokenizer),
            InsertionMode::AfterBody => self.handle_after_body(token, tokenizer),
            InsertionMode::InFrameset => self.handle_in_frameset(token, tokenizer),
            InsertionMode::AfterFrameset => self.handle_after_frameset(token, tokenizer),
            InsertionMode::AfterAfterBody => self.handle_after_after_body(token, tokenizer),
            InsertionMode::AfterAfterFrameset => self.handle_after_after_frameset(token, tokenizer),
        }
    }

    fn handle_initial(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character(c) if is_whitespace(c) => {}
            Token::Comment(text) => {
                let root = self.document.root;
                self.insert_comment(text, Some(root));
            }
            Token::Doctype {
                name,
                public_id,
                system_id,
                force_quirks,
            } => {
                let dt_name = name.unwrap_or_default();
                let pub_id = public_id.unwrap_or_default();
                let sys_id = system_id.unwrap_or_default();
                if force_quirks || dt_name != "html" || is_quirks_doctype(&pub_id, &sys_id) {
                    self.document.quirks_mode = QuirksMode::Quirks;
                } else if is_limited_quirks_doctype(&pub_id, &sys_id) {
                    self.document.quirks_mode = QuirksMode::LimitedQuirks;
                }
                let dt = self.document.create_node(NodeData::DocumentType {
                    name: dt_name,
                    public_id: pub_id,
                    system_id: sys_id,
                });
                self.document.append_child(self.document.root, dt);
                self.mode = InsertionMode::BeforeHtml;
            }
            other => {
                self.document.quirks_mode = QuirksMode::Quirks;
                self.mode = InsertionMode::BeforeHtml;
                self.process_token(other, tokenizer);
            }
        }
    }

    fn handle_before_html(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Doctype { .. } => {}
            Token::Character(c) if is_whitespace(c) => {}
            Token::Comment(text) => {
                let root = self.document.root;
                self.insert_comment(text, Some(root));
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "html" => {
                self.insert_element("html", attributes.clone());
                self.mode = InsertionMode::BeforeHead;
            }
            Token::EndTag { ref name, .. }
                if !matches!(name.as_str(), "head" | "body" | "html" | "br") => {}
            other => {
                self.insert_element("html", vec![]);
                self.mode = InsertionMode::BeforeHead;
                self.process_token(other, tokenizer);
            }
        }
    }

    fn handle_before_head(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character(c) if is_whitespace(c) => {}
            Token::Comment(text) => self.insert_comment(text, None),
            Token::Doctype { .. } => {}
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "head" => {
                let id = self.insert_element("head", attributes.clone());
                self.head_element = Some(id);
                self.mode = InsertionMode::InHead;
            }
            Token::EndTag { ref name, .. }
                if !matches!(name.as_str(), "head" | "body" | "html" | "br") => {}
            other => {
                let id = self.insert_element("head", vec![]);
                self.head_element = Some(id);
                self.mode = InsertionMode::InHead;
                self.process_token(other, tokenizer);
            }
        }
    }

    fn handle_in_head(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character(c) if is_whitespace(c) => self.insert_text(c),
            Token::Comment(text) => self.insert_comment(text, None),
            Token::Doctype { .. } => {}
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(
                name.as_str(),
                "base" | "basefont" | "bgsound" | "link" | "meta"
            ) =>
            {
                self.insert_element(name, attributes.clone());
                self.open_elements.pop();
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "title" => {
                self.insert_element("title", attributes.clone());
                tokenizer.set_state(TokenizerState::Rcdata);
                self.original_mode = self.mode;
                self.mode = InsertionMode::Text;
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "style" | "noframes") => {
                self.insert_element(name, attributes.clone());
                tokenizer.set_state(TokenizerState::Rawtext);
                self.original_mode = self.mode;
                self.mode = InsertionMode::Text;
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "script" => {
                self.insert_element("script", attributes.clone());
                tokenizer.set_state(TokenizerState::ScriptData);
                self.original_mode = self.mode;
                self.mode = InsertionMode::Text;
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "noscript" => {
                self.insert_element("noscript", attributes.clone());
                self.mode = InsertionMode::InHeadNoscript;
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "template" => {
                self.insert_element("template", attributes.clone());
                self.active_formatting.push(FormattingEntry::Marker);
                self.frameset_ok = false;
                self.mode = InsertionMode::InTemplate;
                self.template_modes.push(InsertionMode::InTemplate);
            }
            Token::EndTag { ref name, .. } if name == "template" => {
                if self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"))
                {
                    self.generate_implied_end_tags(None);
                    self.pop_until("template");
                    self.clear_active_formatting_to_marker();
                    self.template_modes.pop();
                    self.reset_insertion_mode();
                }
            }
            Token::EndTag { ref name, .. } if name == "head" => {
                self.open_elements.pop();
                self.mode = InsertionMode::AfterHead;
            }
            Token::EndTag { ref name, .. } if !matches!(name.as_str(), "body" | "html" | "br") => {}
            other => {
                self.open_elements.pop();
                self.mode = InsertionMode::AfterHead;
                self.process_token(other, tokenizer);
            }
        }
    }

    fn handle_in_head_noscript(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Doctype { .. } => {}
            Token::StartTag { ref name, .. } if name == "html" => {
                self.handle_in_body(token, tokenizer);
            }
            Token::EndTag { ref name, .. } if name == "noscript" => {
                self.open_elements.pop();
                self.mode = InsertionMode::InHead;
            }
            Token::Character(c) if is_whitespace(c) => {
                self.handle_in_head(Token::Character(c), tokenizer);
            }
            Token::Comment(_) => self.handle_in_head(token, tokenizer),
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "basefont" | "bgsound" | "link" | "meta" | "noframes" | "style"
                ) =>
            {
                self.handle_in_head(token, tokenizer);
            }
            Token::StartTag { ref name, .. } if matches!(name.as_str(), "head" | "noscript") => {}
            Token::EndTag { ref name, .. } if name == "br" => {
                self.open_elements.pop();
                self.mode = InsertionMode::InHead;
                self.process_token(token, tokenizer);
            }
            Token::EndTag { .. } => {}
            other => {
                self.open_elements.pop();
                self.mode = InsertionMode::InHead;
                self.process_token(other, tokenizer);
            }
        }
    }

    fn handle_after_head(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character(c) if is_whitespace(c) => self.insert_text(c),
            Token::Comment(text) => self.insert_comment(text, None),
            Token::Doctype { .. } => {}
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "body" => {
                self.insert_element("body", attributes.clone());
                self.frameset_ok = false;
                self.mode = InsertionMode::InBody;
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "frameset" => {
                self.insert_element("frameset", attributes.clone());
                self.mode = InsertionMode::InFrameset;
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "base"
                        | "basefont"
                        | "bgsound"
                        | "link"
                        | "meta"
                        | "script"
                        | "style"
                        | "template"
                        | "title"
                ) =>
            {
                if let Some(head_id) = self.head_element {
                    self.open_elements.push(head_id);
                    self.handle_in_head(token, tokenizer);
                    self.open_elements.retain(|&id| id != head_id);
                }
            }
            Token::EndTag { ref name, .. } if !matches!(name.as_str(), "body" | "html" | "br") => {}
            other => {
                self.insert_element("body", vec![]);
                self.mode = InsertionMode::InBody;
                self.process_token(other, tokenizer);
            }
        }
    }

    fn handle_text(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character('\n') if self.ignore_next_lf => {
                self.ignore_next_lf = false;
            }
            Token::Character(c) => {
                self.ignore_next_lf = false;
                self.insert_text(c);
            }
            Token::CharactersRange(start, end) => {
                let s = tokenizer.slice(start, end);
                let slice = if self.ignore_next_lf {
                    self.ignore_next_lf = false;
                    s.strip_prefix('\n').unwrap_or(s)
                } else {
                    s
                };
                self.insert_text_str(slice);
            }
            Token::EndOfFile => {
                self.open_elements.pop();
                self.mode = self.original_mode;
                self.process_token(Token::EndOfFile, tokenizer);
            }
            Token::EndTag { .. } => {
                self.open_elements.pop();
                self.mode = self.original_mode;
            }
            _ => {}
        }
    }

    fn handle_in_body(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character('\0') => {}
            Token::Character('\n') if self.ignore_next_lf => {
                self.ignore_next_lf = false;
            }
            Token::Character(c) if is_whitespace(c) => {
                self.ignore_next_lf = false;
                self.reconstruct_active_formatting();
                self.insert_text(c);
            }
            Token::Character(c) => {
                self.ignore_next_lf = false;
                self.reconstruct_active_formatting();
                self.frameset_ok = false;
                self.insert_text(c);
            }
            Token::CharactersRange(start, end) => {
                let s = tokenizer.slice(start, end);
                let slice = if self.ignore_next_lf {
                    self.ignore_next_lf = false;
                    s.strip_prefix('\n').unwrap_or(s)
                } else {
                    s
                };
                if !slice.is_empty() {
                    self.reconstruct_active_formatting();
                    if slice
                        .bytes()
                        .any(|b| !matches!(b, b'\t' | b'\n' | 0x0C | b' '))
                    {
                        self.frameset_ok = false;
                    }
                    self.insert_text_str(slice);
                }
            }
            Token::Comment(text) => self.insert_comment(text, None),
            Token::Doctype { .. } => {}
            Token::EndOfFile => {
                if !self.template_modes.is_empty() {
                    self.handle_in_template(Token::EndOfFile, tokenizer);
                } else {
                    self.open_elements.clear();
                }
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "html" => {
                let has_template = self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"));
                if !has_template
                    && let Some(&html_id) = self.open_elements.first()
                    && let NodeData::Element {
                        attributes: existing,
                        ..
                    } = &mut self.document.get_mut(html_id).data
                {
                    for attr in attributes {
                        if !existing.iter().any(|a| a.name == attr.name) {
                            existing.push(attr.clone());
                        }
                    }
                }
            }

            Token::StartTag { ref name, .. } if name == "head" => {}
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "body" => {
                let has_template = self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"));
                if !has_template
                    && self.open_elements.len() >= 2
                    && self.document.get(self.open_elements[1]).tag_name() == Some("body")
                {
                    self.frameset_ok = false;
                    let body_id = self.open_elements[1];
                    if let NodeData::Element {
                        attributes: existing,
                        ..
                    } = &mut self.document.get_mut(body_id).data
                    {
                        for attr in attributes {
                            if !existing.iter().any(|a| a.name == attr.name) {
                                existing.push(attr.clone());
                            }
                        }
                    }
                }
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "frameset" => {
                if !self.is_fragment && self.frameset_ok && self.open_elements.len() >= 2 {
                    let body_id = self.open_elements[1];
                    let html_id = self.open_elements[0];
                    self.document.remove_child(html_id, body_id);
                    self.open_elements.truncate(1);
                    self.insert_element("frameset", attributes.clone());
                    self.mode = InsertionMode::InFrameset;
                }
            }

            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption"
                        | "col"
                        | "colgroup"
                        | "frame"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) => {}

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "rb" | "rtc") => {
                if self.has_in_default_scope("ruby") {
                    self.generate_implied_end_tags(None);
                }
                self.reconstruct_active_formatting();
                self.insert_element(name, attributes.clone());
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "rp" | "rt") => {
                if self.has_in_default_scope("ruby") {
                    self.generate_implied_end_tags(Some("rtc"));
                }
                self.reconstruct_active_formatting();
                self.insert_element(name, attributes.clone());
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(
                name.as_str(),
                "base"
                    | "basefont"
                    | "bgsound"
                    | "link"
                    | "meta"
                    | "noframes"
                    | "script"
                    | "style"
                    | "template"
                    | "title"
            ) =>
            {
                self.handle_in_head(
                    Token::StartTag {
                        name: name.clone(),
                        attributes: attributes.clone(),
                        self_closing: false,
                    },
                    tokenizer,
                );
            }
            Token::EndTag { ref name, .. } if name == "template" => {
                self.handle_in_head(token, tokenizer);
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(
                name.as_str(),
                "address"
                    | "article"
                    | "aside"
                    | "blockquote"
                    | "center"
                    | "details"
                    | "dialog"
                    | "dir"
                    | "div"
                    | "dl"
                    | "fieldset"
                    | "figcaption"
                    | "figure"
                    | "footer"
                    | "header"
                    | "hgroup"
                    | "main"
                    | "menu"
                    | "nav"
                    | "ol"
                    | "p"
                    | "search"
                    | "section"
                    | "summary"
                    | "ul"
            ) =>
            {
                self.close_p_element();
                self.insert_element(name, attributes.clone());
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                self.close_p_element();
                if self
                    .current_tag_name()
                    .is_some_and(|t| matches!(t, "h1" | "h2" | "h3" | "h4" | "h5" | "h6"))
                {
                    self.open_elements.pop();
                }
                self.insert_element(name, attributes.clone());
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "li" => {
                self.frameset_ok = false;
                for &id in self.open_elements.iter().rev() {
                    if let Some(tag) = self.document.get(id).tag_name() {
                        if tag == "li" {
                            self.generate_implied_end_tags(Some("li"));
                            self.pop_until("li");
                            break;
                        }
                        if is_special_element(tag) && !matches!(tag, "address" | "div" | "p") {
                            break;
                        }
                    }
                }
                self.close_p_element();
                self.insert_element("li", attributes.clone());
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "dd" | "dt") => {
                self.frameset_ok = false;
                for &id in self.open_elements.iter().rev() {
                    if let Some(tag) = self.document.get(id).tag_name() {
                        if tag == "dd" || tag == "dt" {
                            let tag_owned = tag.to_string();
                            self.generate_implied_end_tags(Some(&tag_owned));
                            self.pop_until(&tag_owned);
                            break;
                        }
                        if is_special_element(tag) && !matches!(tag, "address" | "div" | "p") {
                            break;
                        }
                    }
                }
                self.close_p_element();
                self.insert_element(name, attributes.clone());
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "a" => {
                let existing_a = self
                    .active_formatting
                    .iter()
                    .rev()
                    .take_while(|e| !matches!(e, FormattingEntry::Marker))
                    .find_map(|e| match e {
                        FormattingEntry::Element {
                            node_id, tag_name, ..
                        } if tag_name == "a" => Some(*node_id),
                        _ => None,
                    });
                if let Some(a_id) = existing_a {
                    self.run_adoption_agency("a");
                    self.active_formatting.retain(|e| !matches!(e, FormattingEntry::Element { node_id, .. } if *node_id == a_id));
                    self.open_elements.retain(|&id| id != a_id);
                }
                self.reconstruct_active_formatting();
                let id = self.insert_element("a", attributes.clone());
                self.push_active_formatting(id, "a", attributes.clone());
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "nobr" => {
                self.reconstruct_active_formatting();
                if self.has_in_default_scope("nobr") {
                    self.run_adoption_agency("nobr");
                    self.reconstruct_active_formatting();
                }
                let id = self.insert_element("nobr", attributes.clone());
                self.push_active_formatting(id, "nobr", attributes.clone());
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if is_formatting_tag(name) => {
                self.reconstruct_active_formatting();
                let id = self.insert_element(name, attributes.clone());
                self.push_active_formatting(id, name, attributes.clone());
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "button" => {
                if self.has_in_default_scope("button") {
                    self.generate_implied_end_tags(None);
                    self.pop_until("button");
                }
                self.reconstruct_active_formatting();
                self.insert_element("button", attributes.clone());
                self.frameset_ok = false;
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "image" => {
                self.reconstruct_active_formatting();
                self.insert_element("img", attributes.clone());
                self.open_elements.pop();
                self.frameset_ok = false;
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "hr" => {
                self.close_p_element();
                self.reconstruct_active_formatting();
                self.insert_element("hr", attributes.clone());
                self.open_elements.pop();
                self.frameset_ok = false;
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "optgroup" | "option") => {
                if self.current_tag_name() == Some("option") {
                    self.open_elements.pop();
                }
                self.reconstruct_active_formatting();
                self.insert_element(name, attributes.clone());
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "applet" | "marquee" | "object") => {
                self.reconstruct_active_formatting();
                self.insert_element(name, attributes.clone());
                self.active_formatting.push(FormattingEntry::Marker);
                self.frameset_ok = false;
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if is_void_element(name) => {
                self.reconstruct_active_formatting();
                self.insert_element(name, attributes.clone());
                self.open_elements.pop();
                let is_hidden_input = name == "input"
                    && attributes
                        .iter()
                        .any(|a| a.name == "type" && a.value.eq_ignore_ascii_case("hidden"));
                let keeps_frameset = matches!(name.as_str(), "param" | "source" | "track");
                if !is_hidden_input && !keeps_frameset {
                    self.frameset_ok = false;
                }
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "textarea" => {
                self.insert_element("textarea", attributes.clone());
                self.ignore_next_lf = true;
                tokenizer.set_state(TokenizerState::Rcdata);
                self.original_mode = self.mode;
                self.frameset_ok = false;
                self.mode = InsertionMode::Text;
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "pre" | "listing") => {
                self.close_p_element();
                self.insert_element(name, attributes.clone());
                self.ignore_next_lf = true;
                self.frameset_ok = false;
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "xmp" => {
                self.close_p_element();
                self.reconstruct_active_formatting();
                self.frameset_ok = false;
                self.insert_element("xmp", attributes.clone());
                tokenizer.set_state(TokenizerState::Rawtext);
                self.original_mode = self.mode;
                self.mode = InsertionMode::Text;
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "iframe" | "noembed") => {
                self.frameset_ok = false;
                self.insert_element(name, attributes.clone());
                tokenizer.set_state(TokenizerState::Rawtext);
                self.original_mode = self.mode;
                self.mode = InsertionMode::Text;
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "plaintext" => {
                self.close_p_element();
                self.insert_element("plaintext", attributes.clone());
                tokenizer.set_state(TokenizerState::Plaintext);
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "form" => {
                if self.form_element.is_none()
                    || self
                        .open_elements
                        .iter()
                        .any(|&id| self.document.get(id).tag_name() == Some("template"))
                {
                    self.close_p_element();
                    let id = self.insert_element("form", attributes.clone());
                    if !self
                        .open_elements
                        .iter()
                        .any(|&eid| self.document.get(eid).tag_name() == Some("template"))
                    {
                        self.form_element = Some(id);
                    }
                }
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "select" => {
                self.reconstruct_active_formatting();
                self.insert_element("select", attributes.clone());
                self.frameset_ok = false;
                self.mode = match self.mode {
                    InsertionMode::InTable
                    | InsertionMode::InCaption
                    | InsertionMode::InTableBody
                    | InsertionMode::InRow
                    | InsertionMode::InCell => InsertionMode::InSelectInTable,
                    _ => InsertionMode::InSelect,
                };
            }

            Token::StartTag {
                ref name,
                mut attributes,
                self_closing,
            } if name == "svg" => {
                self.reconstruct_active_formatting();
                adjust_svg_attributes(&mut attributes);
                self.insert_element_ns("svg", Namespace::Svg, attributes);
                if self_closing {
                    self.open_elements.pop();
                }
            }

            Token::StartTag {
                ref name,
                mut attributes,
                self_closing,
            } if name == "math" => {
                self.reconstruct_active_formatting();
                adjust_mathml_attributes(&mut attributes);
                self.insert_element_ns("math", Namespace::MathMl, attributes);
                if self_closing {
                    self.open_elements.pop();
                }
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "table" => {
                if self.document.quirks_mode != QuirksMode::Quirks {
                    self.close_p_element();
                }
                self.insert_element("table", attributes.clone());
                self.frameset_ok = false;
                self.mode = InsertionMode::InTable;
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } => {
                self.reconstruct_active_formatting();
                self.insert_element(name, attributes.clone());
            }

            Token::EndTag { ref name, .. } if name == "body" => {
                if self.has_in_default_scope("body") {
                    self.mode = InsertionMode::AfterBody;
                }
            }

            Token::EndTag { ref name, .. } if name == "html" => {
                if self.has_in_default_scope("body") {
                    self.mode = InsertionMode::AfterBody;
                    self.process_token(
                        Token::EndTag {
                            name: "html".into(),
                            attributes: vec![],
                            self_closing: false,
                        },
                        tokenizer,
                    );
                }
            }

            Token::EndTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "address"
                        | "article"
                        | "aside"
                        | "blockquote"
                        | "button"
                        | "center"
                        | "details"
                        | "dialog"
                        | "dir"
                        | "div"
                        | "dl"
                        | "fieldset"
                        | "figcaption"
                        | "figure"
                        | "footer"
                        | "header"
                        | "hgroup"
                        | "listing"
                        | "main"
                        | "menu"
                        | "nav"
                        | "ol"
                        | "pre"
                        | "search"
                        | "section"
                        | "summary"
                        | "ul"
                ) =>
            {
                if self.has_in_default_scope(name) {
                    self.generate_implied_end_tags(None);
                    self.pop_until(name);
                }
            }

            Token::EndTag { ref name, .. }
                if matches!(name.as_str(), "applet" | "marquee" | "object") =>
            {
                if self.has_in_default_scope(name) {
                    self.generate_implied_end_tags(None);
                    self.pop_until(name);
                    self.clear_active_formatting_to_marker();
                }
            }

            Token::EndTag { ref name, .. } if matches!(name.as_str(), "dd" | "dt") => {
                if self.has_in_default_scope(name) {
                    self.generate_implied_end_tags(Some(name));
                    self.pop_until(name);
                }
            }

            Token::EndTag { ref name, .. } if name == "form" => {
                let has_template = self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"));
                if !has_template {
                    let node = self.form_element.take();
                    if let Some(form_id) = node
                        && self.has_in_default_scope("form")
                    {
                        self.generate_implied_end_tags(None);
                        self.open_elements.retain(|&id| id != form_id);
                    }
                } else if self.has_in_default_scope("form") {
                    self.generate_implied_end_tags(None);
                    self.pop_until("form");
                }
            }

            Token::EndTag { ref name, .. } if name == "p" => {
                if !self.has_in_button_scope("p") {
                    self.insert_element("p", vec![]);
                }
                self.close_p_element();
            }

            Token::EndTag { ref name, .. } if name == "li" => {
                if self.has_in_list_item_scope("li") {
                    self.generate_implied_end_tags(Some("li"));
                    self.pop_until("li");
                }
            }

            Token::EndTag { ref name, .. }
                if matches!(name.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6") =>
            {
                if self.has_in_default_scope("h1")
                    || self.has_in_default_scope("h2")
                    || self.has_in_default_scope("h3")
                    || self.has_in_default_scope("h4")
                    || self.has_in_default_scope("h5")
                    || self.has_in_default_scope("h6")
                {
                    self.generate_implied_end_tags(None);
                    while let Some(id) = self.open_elements.pop() {
                        if self
                            .document
                            .get(id)
                            .tag_name()
                            .is_some_and(|t| matches!(t, "h1" | "h2" | "h3" | "h4" | "h5" | "h6"))
                        {
                            break;
                        }
                    }
                }
            }

            Token::EndTag { ref name, .. } if is_formatting_tag(name) => {
                self.run_adoption_agency(name);
            }

            Token::EndTag { ref name, .. } if name == "br" => {
                self.reconstruct_active_formatting();
                self.insert_element("br", vec![]);
                self.open_elements.pop();
            }

            Token::EndTag { ref name, .. } if matches!(name.as_str(), "br" | "p") => {
                while let Some(id) = self.current_node() {
                    if self.document.get(id).namespace() == Some(Namespace::Html)
                        || self.is_html_integration_point(id)
                        || self.is_mathml_text_integration_point(id)
                    {
                        break;
                    }
                    self.open_elements.pop();
                }
                self.process_token_as_html(token, tokenizer);
            }
            Token::EndTag { ref name, .. } => {
                self.any_other_end_tag(name);
            }
        }
    }

    fn handle_in_table(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character(c)
                if matches!(
                    self.current_tag_name(),
                    Some("table" | "tbody" | "tfoot" | "thead" | "tr")
                ) =>
            {
                self.pending_table_chars.clear();
                self.original_mode = self.mode;
                self.mode = InsertionMode::InTableText;
                self.process_token(Token::Character(c), tokenizer);
            }
            Token::Comment(text) => self.insert_comment(text, None),
            Token::Doctype { .. } => {}
            Token::StartTag { ref name, .. } if name == "table" => {
                if self.has_in_table_scope("table") {
                    self.pop_until("table");
                    self.reset_insertion_mode();
                    self.process_token(token, tokenizer);
                }
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "caption" => {
                self.clear_stack_back_to(&["table", "template", "html"]);
                self.active_formatting.push(FormattingEntry::Marker);
                self.insert_element("caption", attributes.clone());
                self.mode = InsertionMode::InCaption;
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "colgroup" => {
                self.clear_stack_back_to(&["table", "template", "html"]);
                self.insert_element("colgroup", attributes.clone());
                self.mode = InsertionMode::InColumnGroup;
            }
            Token::StartTag { ref name, .. } if name == "col" => {
                self.clear_stack_back_to(&["table", "template", "html"]);
                self.insert_element("colgroup", vec![]);
                self.mode = InsertionMode::InColumnGroup;
                self.process_token(token, tokenizer);
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "tbody" | "thead" | "tfoot") => {
                self.clear_stack_back_to(&["table", "template", "html"]);
                self.insert_element(name, attributes.clone());
                self.mode = InsertionMode::InTableBody;
            }
            Token::StartTag { ref name, .. } if matches!(name.as_str(), "tr" | "td" | "th") => {
                self.clear_stack_back_to(&["table", "template", "html"]);
                self.insert_element("tbody", vec![]);
                self.mode = InsertionMode::InTableBody;
                self.process_token(token, tokenizer);
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "style" | "script" | "template") => {
                self.handle_in_head(
                    Token::StartTag {
                        name: name.clone(),
                        attributes: attributes.clone(),
                        self_closing: false,
                    },
                    tokenizer,
                );
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "input"
                && attributes
                    .iter()
                    .any(|a| a.name == "type" && a.value.eq_ignore_ascii_case("hidden")) =>
            {
                self.insert_element("input", attributes.clone());
                self.open_elements.pop();
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "form" => {
                let has_template = self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"));
                if !has_template && self.form_element.is_none() {
                    let id = self.insert_element("form", attributes.clone());
                    self.form_element = Some(id);
                    self.open_elements.pop();
                }
            }
            Token::EndTag { ref name, .. } if name == "template" => {
                self.handle_in_head(token, tokenizer);
            }
            Token::EndTag { ref name, .. } if name == "table" => {
                if self.has_in_table_scope("table") {
                    self.pop_until("table");
                    self.reset_insertion_mode();
                }
            }
            Token::EndTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "body"
                        | "caption"
                        | "col"
                        | "colgroup"
                        | "html"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) => {}
            Token::EndOfFile => {
                let open_opt = self
                    .open_elements
                    .iter()
                    .rev()
                    .copied()
                    .find(|&id| self.document.get(id).tag_name() == Some("option"));
                if let Some(opt_id) = open_opt {
                    self.sync_selectedcontent(opt_id);
                }
                self.handle_in_body(token, tokenizer);
            }
            other => {
                self.foster_parenting = true;
                self.handle_in_body(other, tokenizer);
                self.foster_parenting = false;
            }
        }
    }

    fn handle_in_table_text(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character('\0') => {}
            Token::Character(c) => {
                self.pending_table_chars.push(c);
            }
            Token::CharactersRange(start, end) => {
                self.pending_table_chars
                    .push_str(tokenizer.slice(start, end));
            }
            other => {
                let pending = std::mem::take(&mut self.pending_table_chars);
                let has_non_ws = pending.chars().any(|c| !is_whitespace(c));
                if has_non_ws {
                    self.foster_parenting = true;
                    for c in pending.chars() {
                        self.reconstruct_active_formatting();
                        if !is_whitespace(c) {
                            self.frameset_ok = false;
                        }
                        self.insert_text(c);
                    }
                    self.foster_parenting = false;
                } else {
                    for c in pending.chars() {
                        self.insert_text(c);
                    }
                }
                self.mode = self.original_mode;
                self.process_token(other, tokenizer);
            }
        }
    }

    fn handle_in_caption(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::EndTag { ref name, .. } if name == "caption" => {
                if self.has_in_table_scope("caption") {
                    self.generate_implied_end_tags(None);
                    self.pop_until("caption");
                    self.clear_active_formatting_to_marker();
                    self.mode = InsertionMode::InTable;
                }
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption"
                        | "col"
                        | "colgroup"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) =>
            {
                if self.has_in_table_scope("caption") {
                    self.generate_implied_end_tags(None);
                    self.pop_until("caption");
                    self.clear_active_formatting_to_marker();
                    self.mode = InsertionMode::InTable;
                    self.process_token(token, tokenizer);
                }
            }
            Token::EndTag { ref name, .. } if name == "table" => {
                if self.has_in_table_scope("caption") {
                    self.generate_implied_end_tags(None);
                    self.pop_until("caption");
                    self.clear_active_formatting_to_marker();
                    self.mode = InsertionMode::InTable;
                    self.process_token(token, tokenizer);
                }
            }
            other => self.handle_in_body(other, tokenizer),
        }
    }

    fn handle_in_column_group(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character(c) if is_whitespace(c) => self.insert_text(c),
            Token::Comment(text) => self.insert_comment(text, None),
            Token::Doctype { .. } => {}
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "col" => {
                self.insert_element("col", attributes.clone());
                self.open_elements.pop();
            }
            Token::StartTag { ref name, .. } if name == "template" => {
                self.handle_in_head(token, tokenizer);
            }
            Token::EndTag { ref name, .. } if name == "template" => {
                self.handle_in_head(token, tokenizer);
            }
            Token::EndTag { ref name, .. } if name == "colgroup" => {
                if self.current_tag_name() == Some("colgroup") {
                    self.open_elements.pop();
                    self.mode = InsertionMode::InTable;
                }
            }
            Token::EndTag { ref name, .. } if name == "col" => {}
            Token::EndOfFile => {
                let open_opt = self
                    .open_elements
                    .iter()
                    .rev()
                    .copied()
                    .find(|&id| self.document.get(id).tag_name() == Some("option"));
                if let Some(opt_id) = open_opt {
                    self.sync_selectedcontent(opt_id);
                }
                self.handle_in_body(token, tokenizer);
            }
            other => {
                if self.current_tag_name() == Some("colgroup") {
                    self.open_elements.pop();
                    self.mode = InsertionMode::InTable;
                    self.process_token(other, tokenizer);
                }
            }
        }
    }

    fn handle_in_table_body(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "tr" => {
                self.clear_stack_back_to(&["tbody", "thead", "tfoot", "template", "html"]);
                self.insert_element("tr", attributes.clone());
                self.mode = InsertionMode::InRow;
            }
            Token::StartTag { ref name, .. } if matches!(name.as_str(), "td" | "th") => {
                self.clear_stack_back_to(&["tbody", "thead", "tfoot", "template", "html"]);
                self.insert_element("tr", vec![]);
                self.mode = InsertionMode::InRow;
                self.process_token(token, tokenizer);
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption" | "col" | "colgroup" | "tbody" | "thead" | "tfoot"
                ) =>
            {
                if self.has_in_table_scope("tbody")
                    || self.has_in_table_scope("thead")
                    || self.has_in_table_scope("tfoot")
                {
                    self.clear_stack_back_to(&["tbody", "thead", "tfoot", "template", "html"]);
                    self.open_elements.pop();
                    self.mode = InsertionMode::InTable;
                    self.process_token(token, tokenizer);
                }
            }
            Token::EndTag { ref name, .. }
                if matches!(name.as_str(), "tbody" | "thead" | "tfoot") =>
            {
                if self.has_in_table_scope(name) {
                    self.clear_stack_back_to(&["tbody", "thead", "tfoot", "template", "html"]);
                    self.open_elements.pop();
                    self.mode = InsertionMode::InTable;
                }
            }
            Token::EndTag { ref name, .. } if name == "table" => {
                if self.has_in_table_scope("table") {
                    self.clear_stack_back_to(&["tbody", "thead", "tfoot", "template", "html"]);
                    self.open_elements.pop();
                    self.mode = InsertionMode::InTable;
                    self.process_token(token, tokenizer);
                }
            }
            other => self.handle_in_table(other, tokenizer),
        }
    }

    fn handle_in_row(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if matches!(name.as_str(), "td" | "th") => {
                self.clear_stack_back_to(&["tr", "template", "html"]);
                self.insert_element(name, attributes.clone());
                self.mode = InsertionMode::InCell;
                self.active_formatting.push(FormattingEntry::Marker);
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "tr" | "tbody" | "thead" | "tfoot" | "caption" | "col" | "colgroup"
                ) =>
            {
                if self.has_in_table_scope("tr") {
                    self.clear_stack_back_to(&["tr", "template", "html"]);
                    self.open_elements.pop();
                    self.mode = InsertionMode::InTableBody;
                    self.process_token(token, tokenizer);
                }
            }
            Token::EndTag { ref name, .. } if name == "tr" => {
                if self.has_in_table_scope("tr") {
                    self.clear_stack_back_to(&["tr", "template", "html"]);
                    self.open_elements.pop();
                    self.mode = InsertionMode::InTableBody;
                }
            }
            Token::EndTag { ref name, .. }
                if matches!(name.as_str(), "table" | "tbody" | "thead" | "tfoot") =>
            {
                if self.has_in_table_scope("tr") {
                    self.clear_stack_back_to(&["tr", "template", "html"]);
                    self.open_elements.pop();
                    self.mode = InsertionMode::InTableBody;
                    self.process_token(token, tokenizer);
                }
            }
            other => self.handle_in_table(other, tokenizer),
        }
    }

    fn handle_in_cell(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::EndTag { ref name, .. } if matches!(name.as_str(), "td" | "th") => {
                if self.has_in_table_scope(name) {
                    self.generate_implied_end_tags(None);
                    self.pop_until(name);
                    self.clear_active_formatting_to_marker();
                    self.mode = InsertionMode::InRow;
                }
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption"
                        | "col"
                        | "colgroup"
                        | "tbody"
                        | "td"
                        | "tfoot"
                        | "th"
                        | "thead"
                        | "tr"
                ) =>
            {
                if self.has_in_table_scope("td") || self.has_in_table_scope("th") {
                    self.close_cell();
                    self.process_token(token, tokenizer);
                }
            }
            Token::EndTag { ref name, .. }
                if matches!(name.as_str(), "table" | "tbody" | "thead" | "tfoot" | "tr") =>
            {
                if self.has_in_table_scope(name) {
                    self.close_cell();
                    self.process_token(token, tokenizer);
                }
            }
            other => self.handle_in_body(other, tokenizer),
        }
    }

    fn close_cell(&mut self) {
        self.generate_implied_end_tags(None);
        while let Some(id) = self.open_elements.pop() {
            if matches!(self.document.get(id).tag_name(), Some("td" | "th")) {
                break;
            }
        }
        self.clear_active_formatting_to_marker();
        self.mode = InsertionMode::InRow;
    }

    fn clear_active_formatting_to_marker(&mut self) {
        while let Some(entry) = self.active_formatting.pop() {
            if matches!(entry, FormattingEntry::Marker) {
                break;
            }
        }
    }

    fn clear_stack_back_to(&mut self, targets: &[&str]) {
        while let Some(&id) = self.open_elements.last() {
            let node = self.document.get(id);
            if node.namespace() == Some(Namespace::Html)
                && node.tag_name().is_some_and(|tag| targets.contains(&tag))
            {
                break;
            }
            self.open_elements.pop();
        }
    }

    fn find_descendant_tag(&self, root: NodeId, target: &str) -> Option<NodeId> {
        for &child in &self.document.get(root).children {
            if self.document.get(child).tag_name() == Some(target) {
                return Some(child);
            }
            if let Some(found) = self.find_descendant_tag(child, target) {
                return Some(found);
            }
        }
        None
    }

    fn sync_selectedcontent(&mut self, option_id: NodeId) {
        let Some(select_id) = self
            .open_elements
            .iter()
            .rev()
            .copied()
            .find(|&id| self.document.get(id).tag_name() == Some("select"))
        else {
            return;
        };
        let Some(sc_id) = self.find_descendant_tag(select_id, "selectedcontent") else {
            return;
        };
        let is_selected = self
            .document
            .get(option_id)
            .get_attribute("selected")
            .is_some();
        let sc_empty = self.document.get(sc_id).children.is_empty();
        if sc_empty || is_selected {
            self.document.clear_children(sc_id);
            self.document.clone_children_into(option_id, sc_id);
        }
    }

    fn pop_option_if_current(&mut self) {
        if self.current_tag_name() == Some("option")
            && let Some(opt_id) = self.open_elements.pop()
        {
            self.sync_selectedcontent(opt_id);
        }
    }

    fn handle_in_select(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character('\0') => {}
            Token::Character(c) => {
                self.reconstruct_active_formatting();
                self.insert_text(c);
            }
            Token::CharactersRange(start, end) => {
                self.reconstruct_active_formatting();
                self.insert_text_str(tokenizer.slice(start, end));
            }
            Token::Comment(text) => self.insert_comment(text, None),
            Token::Doctype { .. } => {}
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "option" => {
                self.pop_option_if_current();
                self.reconstruct_active_formatting();
                self.insert_element("option", attributes.clone());
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "optgroup" => {
                self.pop_option_if_current();
                if self.current_tag_name() == Some("optgroup") {
                    self.open_elements.pop();
                }
                self.reconstruct_active_formatting();
                self.insert_element("optgroup", attributes.clone());
            }
            Token::EndTag { ref name, .. } if name == "optgroup" => {
                if self.current_tag_name() == Some("option")
                    && self.open_elements.len() >= 2
                    && self
                        .document
                        .get(self.open_elements[self.open_elements.len() - 2])
                        .tag_name()
                        == Some("optgroup")
                {
                    self.pop_option_if_current();
                }
                if self.current_tag_name() == Some("optgroup") {
                    self.open_elements.pop();
                }
            }
            Token::EndTag { ref name, .. } if name == "option" => {
                self.pop_option_if_current();
            }
            Token::EndTag { ref name, .. } if name == "select" => {
                if self.has_in_select_scope("select") {
                    let open_opt = self
                        .open_elements
                        .iter()
                        .rev()
                        .copied()
                        .find(|&id| self.document.get(id).tag_name() == Some("option"));
                    if let Some(opt_id) = open_opt {
                        self.sync_selectedcontent(opt_id);
                    }
                    self.pop_until("select");
                    self.reset_insertion_mode();
                }
            }
            Token::StartTag { ref name, .. } if name == "select" => {
                if self.has_in_default_scope("select") {
                    self.pop_until("select");
                    self.reset_insertion_mode();
                }
            }
            Token::StartTag { ref name, .. } if matches!(name.as_str(), "input" | "textarea") => {
                if self.has_in_select_scope("select") {
                    self.pop_until("select");
                    self.reset_insertion_mode();
                    self.process_token(token, tokenizer);
                } else if self.is_fragment && name == "textarea" {
                    self.handle_in_body(token, tokenizer);
                }
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "menuitem" => {
                self.insert_element("menuitem", attributes.clone());
                self.open_elements.pop();
            }
            Token::StartTag { ref name, .. } if name == "hr" => {
                self.pop_option_if_current();
                if self.current_tag_name() == Some("optgroup") {
                    self.open_elements.pop();
                }
                self.insert_element("hr", vec![]);
                self.open_elements.pop();
                self.frameset_ok = false;
            }
            Token::StartTag { ref name, .. } if matches!(name.as_str(), "script" | "template") => {
                self.handle_in_head(token, tokenizer);
            }
            Token::EndTag { ref name, .. } if name == "template" => {
                self.handle_in_head(token, tokenizer);
            }
            Token::EndOfFile => {
                let open_opt = self
                    .open_elements
                    .iter()
                    .rev()
                    .copied()
                    .find(|&id| self.document.get(id).tag_name() == Some("option"));
                if let Some(opt_id) = open_opt {
                    self.sync_selectedcontent(opt_id);
                }
                self.handle_in_body(token, tokenizer);
            }
            Token::StartTag { ref name, .. }
                if !matches!(
                    name.as_str(),
                    "caption" | "table" | "tbody" | "tfoot" | "thead" | "tr" | "td" | "th" | "html"
                ) =>
            {
                self.handle_in_body(token, tokenizer);
            }
            Token::EndTag { ref name, .. } if is_formatting_tag(name) => {
                if self.has_in_scope(name, &["select", "html", "template"], true) {
                    self.run_adoption_agency(name);
                }
            }
            Token::EndTag { ref name, .. }
                if !matches!(
                    name.as_str(),
                    "caption"
                        | "table"
                        | "tbody"
                        | "tfoot"
                        | "thead"
                        | "tr"
                        | "td"
                        | "th"
                        | "body"
                        | "html"
                        | "form"
                ) =>
            {
                self.handle_in_body(token, tokenizer);
            }
            _ => {}
        }
    }

    fn handle_in_select_in_table(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption" | "table" | "tbody" | "tfoot" | "thead" | "tr" | "td" | "th"
                ) =>
            {
                self.pop_until("select");
                self.reset_insertion_mode();
                self.process_token(token, tokenizer);
            }
            Token::EndTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption" | "table" | "tbody" | "tfoot" | "thead" | "tr" | "td" | "th"
                ) =>
            {
                if self.has_in_table_scope(name) {
                    self.pop_until("select");
                    self.reset_insertion_mode();
                    self.process_token(token, tokenizer);
                }
            }
            other => self.handle_in_select(other, tokenizer),
        }
    }

    fn handle_in_template(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character(_)
            | Token::CharactersRange(_, _)
            | Token::Comment(_)
            | Token::Doctype { .. } => {
                self.handle_in_body(token, tokenizer);
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "base"
                        | "basefont"
                        | "bgsound"
                        | "link"
                        | "meta"
                        | "noframes"
                        | "script"
                        | "style"
                        | "template"
                        | "title"
                ) =>
            {
                self.handle_in_head(token, tokenizer);
            }
            Token::EndTag { ref name, .. } if name == "template" => {
                self.handle_in_head(token, tokenizer);
            }
            Token::StartTag { ref name, .. }
                if matches!(
                    name.as_str(),
                    "caption" | "colgroup" | "tbody" | "tfoot" | "thead"
                ) =>
            {
                self.template_modes.pop();
                self.template_modes.push(InsertionMode::InTable);
                self.mode = InsertionMode::InTable;
                self.process_token(token, tokenizer);
            }
            Token::StartTag { ref name, .. } if name == "col" => {
                self.template_modes.pop();
                self.template_modes.push(InsertionMode::InColumnGroup);
                self.mode = InsertionMode::InColumnGroup;
                self.process_token(token, tokenizer);
            }
            Token::StartTag { ref name, .. } if name == "tr" => {
                self.template_modes.pop();
                self.template_modes.push(InsertionMode::InTableBody);
                self.mode = InsertionMode::InTableBody;
                self.process_token(token, tokenizer);
            }
            Token::StartTag { ref name, .. } if matches!(name.as_str(), "td" | "th") => {
                self.template_modes.pop();
                self.template_modes.push(InsertionMode::InRow);
                self.mode = InsertionMode::InRow;
                self.process_token(token, tokenizer);
            }
            Token::StartTag { .. } => {
                self.template_modes.pop();
                self.template_modes.push(InsertionMode::InBody);
                self.mode = InsertionMode::InBody;
                self.process_token(token, tokenizer);
            }
            Token::EndOfFile => {
                if self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"))
                {
                    self.pop_until("template");
                    self.clear_active_formatting_to_marker();
                    self.template_modes.pop();
                    self.reset_insertion_mode();
                    self.process_token(Token::EndOfFile, tokenizer);
                } else {
                    self.open_elements.clear();
                }
            }
            _ => {}
        }
    }

    fn handle_in_frameset(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character(c) if is_whitespace(c) => self.insert_text(c),
            Token::Comment(text) => self.insert_comment(text, None),
            Token::StartTag { ref name, .. } if name == "html" => {
                self.handle_in_body(token, tokenizer);
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "frameset" => {
                self.insert_element("frameset", attributes.clone());
            }
            Token::EndTag { ref name, .. } if name == "frameset" => {
                if self.current_tag_name() != Some("html") {
                    self.open_elements.pop();
                    if !self.is_fragment && self.current_tag_name() != Some("frameset") {
                        self.mode = InsertionMode::AfterFrameset;
                    }
                }
            }
            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "frame" => {
                self.insert_element("frame", attributes.clone());
                self.open_elements.pop();
            }
            Token::StartTag { ref name, .. } if name == "noframes" => {
                self.handle_in_head(token, tokenizer);
            }
            Token::EndOfFile => {
                if !self.template_modes.is_empty() {
                    self.handle_in_template(Token::EndOfFile, tokenizer);
                } else {
                    self.open_elements.clear();
                }
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "html" => {
                let has_template = self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"));
                if !has_template
                    && let Some(&html_id) = self.open_elements.first()
                    && let NodeData::Element {
                        attributes: existing,
                        ..
                    } = &mut self.document.get_mut(html_id).data
                {
                    for attr in attributes {
                        if !existing.iter().any(|a| a.name == attr.name) {
                            existing.push(attr.clone());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_after_frameset(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character(c) if is_whitespace(c) => self.insert_text(c),
            Token::Comment(text) => self.insert_comment(text, None),
            Token::StartTag { ref name, .. } if name == "html" => {
                self.handle_in_body(token, tokenizer);
            }
            Token::EndTag { ref name, .. } if name == "html" => {
                self.mode = InsertionMode::AfterAfterFrameset;
            }
            Token::StartTag { ref name, .. } if name == "noframes" => {
                self.handle_in_head(token, tokenizer);
            }
            Token::EndOfFile => {
                if !self.template_modes.is_empty() {
                    self.handle_in_template(Token::EndOfFile, tokenizer);
                } else {
                    self.open_elements.clear();
                }
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "html" => {
                let has_template = self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"));
                if !has_template
                    && let Some(&html_id) = self.open_elements.first()
                    && let NodeData::Element {
                        attributes: existing,
                        ..
                    } = &mut self.document.get_mut(html_id).data
                {
                    for attr in attributes {
                        if !existing.iter().any(|a| a.name == attr.name) {
                            existing.push(attr.clone());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_after_after_frameset(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Comment(text) => {
                let root = self.document.root;
                self.insert_comment(text, Some(root));
            }
            Token::Character(c) if is_whitespace(c) => {
                self.handle_in_body(Token::Character(c), tokenizer);
            }
            Token::StartTag { ref name, .. } if name == "html" => {
                self.handle_in_body(token, tokenizer);
            }
            Token::StartTag { ref name, .. } if name == "noframes" => {
                self.handle_in_head(token, tokenizer);
            }
            Token::EndOfFile => {
                if !self.template_modes.is_empty() {
                    self.handle_in_template(Token::EndOfFile, tokenizer);
                } else {
                    self.open_elements.clear();
                }
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "html" => {
                let has_template = self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"));
                if !has_template
                    && let Some(&html_id) = self.open_elements.first()
                    && let NodeData::Element {
                        attributes: existing,
                        ..
                    } = &mut self.document.get_mut(html_id).data
                {
                    for attr in attributes {
                        if !existing.iter().any(|a| a.name == attr.name) {
                            existing.push(attr.clone());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_after_body(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Character(c) if is_whitespace(c) => {
                self.handle_in_body(Token::Character(c), tokenizer);
            }
            Token::Comment(text) => {
                let html_id = self.open_elements.first().copied();
                self.insert_comment(text, html_id);
            }
            Token::EndTag { ref name, .. } if name == "html" => {
                self.mode = InsertionMode::AfterAfterBody;
            }
            Token::EndOfFile => {
                if !self.template_modes.is_empty() {
                    self.handle_in_template(Token::EndOfFile, tokenizer);
                } else {
                    self.open_elements.clear();
                }
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "html" => {
                let has_template = self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"));
                if !has_template
                    && let Some(&html_id) = self.open_elements.first()
                    && let NodeData::Element {
                        attributes: existing,
                        ..
                    } = &mut self.document.get_mut(html_id).data
                {
                    for attr in attributes {
                        if !existing.iter().any(|a| a.name == attr.name) {
                            existing.push(attr.clone());
                        }
                    }
                }
            }
            other => {
                self.mode = InsertionMode::InBody;
                self.process_token(other, tokenizer);
            }
        }
    }

    fn handle_after_after_body(&mut self, token: Token, tokenizer: &mut Tokenizer) {
        match token {
            Token::Comment(text) => {
                let target = if self.is_fragment {
                    self.open_elements.first().copied()
                } else {
                    Some(self.document.root)
                };
                self.insert_comment(text, target);
            }
            Token::Character(c) if is_whitespace(c) => {
                self.handle_in_body(Token::Character(c), tokenizer);
            }
            Token::EndOfFile => {
                if !self.template_modes.is_empty() {
                    self.handle_in_template(Token::EndOfFile, tokenizer);
                } else {
                    self.open_elements.clear();
                }
            }

            Token::StartTag {
                ref name,
                ref attributes,
                ..
            } if name == "html" => {
                let has_template = self
                    .open_elements
                    .iter()
                    .any(|&id| self.document.get(id).tag_name() == Some("template"));
                if !has_template
                    && let Some(&html_id) = self.open_elements.first()
                    && let NodeData::Element {
                        attributes: existing,
                        ..
                    } = &mut self.document.get_mut(html_id).data
                {
                    for attr in attributes {
                        if !existing.iter().any(|a| a.name == attr.name) {
                            existing.push(attr.clone());
                        }
                    }
                }
            }
            other => {
                self.mode = InsertionMode::InBody;
                self.process_token(other, tokenizer);
            }
        }
    }
}

impl Default for TreeBuilder {
    fn default() -> Self {
        Self::new()
    }
}

fn is_whitespace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{000C}' | ' ')
}

fn is_void_element(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "basefont"
            | "bgsound"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "keygen"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_implied_end_tag(tag: &str) -> bool {
    matches!(
        tag,
        "dd" | "dt" | "li" | "optgroup" | "option" | "p" | "rb" | "rp" | "rt" | "rtc"
    )
}

fn is_formatting_tag(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "b"
            | "big"
            | "code"
            | "em"
            | "font"
            | "i"
            | "nobr"
            | "s"
            | "small"
            | "strike"
            | "strong"
            | "tt"
            | "u"
    )
}

fn is_special_node(doc: &Document, id: NodeId) -> bool {
    let node = doc.get(id);
    match node.namespace() {
        Some(Namespace::Html) => node.tag_name().is_some_and(is_special_element),
        Some(Namespace::MathMl) => matches!(
            node.tag_name(),
            Some("mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml")
        ),
        Some(Namespace::Svg) => {
            matches!(node.tag_name(), Some("foreignObject" | "desc" | "title"))
        }
        None => false,
    }
}

fn is_special_element(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "applet"
            | "area"
            | "article"
            | "aside"
            | "base"
            | "basefont"
            | "bgsound"
            | "blockquote"
            | "body"
            | "br"
            | "button"
            | "caption"
            | "center"
            | "col"
            | "colgroup"
            | "dd"
            | "details"
            | "dir"
            | "div"
            | "dl"
            | "dt"
            | "embed"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "frame"
            | "frameset"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "head"
            | "header"
            | "hgroup"
            | "hr"
            | "html"
            | "iframe"
            | "img"
            | "input"
            | "li"
            | "link"
            | "listing"
            | "main"
            | "marquee"
            | "menu"
            | "meta"
            | "nav"
            | "noembed"
            | "noframes"
            | "noscript"
            | "object"
            | "ol"
            | "p"
            | "param"
            | "plaintext"
            | "pre"
            | "script"
            | "section"
            | "select"
            | "source"
            | "style"
            | "summary"
            | "table"
            | "tbody"
            | "td"
            | "template"
            | "textarea"
            | "tfoot"
            | "th"
            | "thead"
            | "title"
            | "tr"
            | "track"
            | "ul"
            | "wbr"
            | "xmp"
    )
}

fn is_quirks_doctype(public_id: &str, system_id: &str) -> bool {
    let pub_lower = public_id.to_ascii_lowercase();
    let sys_lower = system_id.to_ascii_lowercase();
    if sys_lower == "http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd" {
        return true;
    }
    if pub_lower == "html"
        || pub_lower.starts_with("-//w3c//dtd html 3.2")
        || pub_lower.starts_with("-//w3c//dtd html 4.0 frameset//")
        || pub_lower.starts_with("-//w3c//dtd html 4.0 transitional//")
        || pub_lower.starts_with("-//w3c//dtd html 4.01 frameset//")
        || pub_lower.starts_with("-//w3c//dtd html 4.01 transitional//")
        || pub_lower.starts_with("-//w3o//dtd w3 html 3.0//")
        || pub_lower.starts_with("-//microsoft//dtd internet explorer")
        || pub_lower.starts_with("-//netscape comm. corp.//dtd html")
        || pub_lower.starts_with("-//ietf//dtd html")
        || pub_lower.starts_with("-//advasoft ltd//dtd html 3.0 aswedit + extensions//")
        || pub_lower.starts_with("-//as//dtd html 3.0 aswedit + extensions//")
        || pub_lower.starts_with("-//spyglass//dtd html 2.0 extended//")
        || pub_lower.starts_with("-//sq//dtd html 2.0 hotmetal + extensions//")
        || pub_lower.starts_with("-//sun microsystems corp.//dtd hotjava")
        || pub_lower.starts_with("-//webtechs//dtd mozilla html")
    {
        return true;
    }
    if system_id.is_empty()
        && (pub_lower.starts_with("-//w3c//dtd html 4.01 frameset//")
            || pub_lower.starts_with("-//w3c//dtd html 4.01 transitional//"))
    {
        return true;
    }
    false
}

fn is_limited_quirks_doctype(public_id: &str, system_id: &str) -> bool {
    let pub_lower = public_id.to_ascii_lowercase();
    if pub_lower.starts_with("-//w3c//dtd xhtml 1.0 frameset//")
        || pub_lower.starts_with("-//w3c//dtd xhtml 1.0 transitional//")
    {
        return true;
    }
    if !system_id.is_empty()
        && (pub_lower.starts_with("-//w3c//dtd html 4.01 frameset//")
            || pub_lower.starts_with("-//w3c//dtd html 4.01 transitional//"))
    {
        return true;
    }
    false
}

fn is_foreign_breakout_tag(tag: &str) -> bool {
    matches!(
        tag,
        "b" | "big"
            | "blockquote"
            | "body"
            | "br"
            | "center"
            | "code"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "em"
            | "embed"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "head"
            | "hr"
            | "i"
            | "img"
            | "li"
            | "listing"
            | "menu"
            | "meta"
            | "nobr"
            | "ol"
            | "p"
            | "pre"
            | "ruby"
            | "s"
            | "small"
            | "span"
            | "strong"
            | "strike"
            | "sub"
            | "sup"
            | "table"
            | "tt"
            | "u"
            | "ul"
            | "var"
    )
}

fn adjust_svg_tag_name(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("fe") {
        let suffix = match rest {
            "blend" => "feBlend",
            "colormatrix" => "feColorMatrix",
            "componenttransfer" => "feComponentTransfer",
            "composite" => "feComposite",
            "convolvematrix" => "feConvolveMatrix",
            "diffuselighting" => "feDiffuseLighting",
            "displacementmap" => "feDisplacementMap",
            "distantlight" => "feDistantLight",
            "flood" => "feFlood",
            "funca" => "feFuncA",
            "funcb" => "feFuncB",
            "funcg" => "feFuncG",
            "funcr" => "feFuncR",
            "gaussianblur" => "feGaussianBlur",
            "image" => "feImage",
            "merge" => "feMerge",
            "mergenode" => "feMergeNode",
            "morphology" => "feMorphology",
            "offset" => "feOffset",
            "pointlight" => "fePointLight",
            "specularlighting" => "feSpecularLighting",
            "spotlight" => "feSpotLight",
            "tile" => "feTile",
            "turbulence" => "feTurbulence",
            _ => name,
        };
        return suffix.to_string();
    }
    let adjusted = match name {
        "altglyph" => "altGlyph",
        "altglyphdef" => "altGlyphDef",
        "altglyphitem" => "altGlyphItem",
        "animatecolor" => "animateColor",
        "animatemotion" => "animateMotion",
        "animatetransform" => "animateTransform",
        "clippath" => "clipPath",
        "foreignobject" => "foreignObject",
        "glyphref" => "glyphRef",
        "lineargradient" => "linearGradient",
        "radialgradient" => "radialGradient",
        "textpath" => "textPath",
        _ => name,
    };
    adjusted.to_string()
}

fn adjust_svg_attributes(attrs: &mut [Attribute]) {
    for attr in attrs.iter_mut() {
        let mapped = match attr.name.as_ref() {
            "attributename" => Some("attributeName"),
            "attributetype" => Some("attributeType"),
            "basefrequency" => Some("baseFrequency"),
            "baseprofile" => Some("baseProfile"),
            "calcmode" => Some("calcMode"),
            "clippathunits" => Some("clipPathUnits"),
            "diffuseconstant" => Some("diffuseConstant"),
            "edgemode" => Some("edgeMode"),
            "filterunits" => Some("filterUnits"),
            "glyphref" => Some("glyphRef"),
            "gradienttransform" => Some("gradientTransform"),
            "gradientunits" => Some("gradientUnits"),
            "kernelmatrix" => Some("kernelMatrix"),
            "kernelunitlength" => Some("kernelUnitLength"),
            "keypoints" => Some("keyPoints"),
            "keysplines" => Some("keySplines"),
            "keytimes" => Some("keyTimes"),
            "lengthadjust" => Some("lengthAdjust"),
            "limitingconeangle" => Some("limitingConeAngle"),
            "markerheight" => Some("markerHeight"),
            "markerunits" => Some("markerUnits"),
            "markerwidth" => Some("markerWidth"),
            "maskcontentunits" => Some("maskContentUnits"),
            "maskunits" => Some("maskUnits"),
            "numoctaves" => Some("numOctaves"),
            "pathlength" => Some("pathLength"),
            "patterncontentunits" => Some("patternContentUnits"),
            "patterntransform" => Some("patternTransform"),
            "patternunits" => Some("patternUnits"),
            "pointsatx" => Some("pointsAtX"),
            "pointsaty" => Some("pointsAtY"),
            "pointsatz" => Some("pointsAtZ"),
            "preservealpha" => Some("preserveAlpha"),
            "preserveaspectratio" => Some("preserveAspectRatio"),
            "primitiveunits" => Some("primitiveUnits"),
            "refx" => Some("refX"),
            "refy" => Some("refY"),
            "repeatcount" => Some("repeatCount"),
            "repeatdur" => Some("repeatDur"),
            "requiredextensions" => Some("requiredExtensions"),
            "requiredfeatures" => Some("requiredFeatures"),
            "specularconstant" => Some("specularConstant"),
            "specularexponent" => Some("specularExponent"),
            "spreadmethod" => Some("spreadMethod"),
            "startoffset" => Some("startOffset"),
            "stddeviation" => Some("stdDeviation"),
            "stitchtiles" => Some("stitchTiles"),
            "surfacescale" => Some("surfaceScale"),
            "systemlanguage" => Some("systemLanguage"),
            "tablevalues" => Some("tableValues"),
            "targetx" => Some("targetX"),
            "targety" => Some("targetY"),
            "textlength" => Some("textLength"),
            "viewbox" => Some("viewBox"),
            "viewtarget" => Some("viewTarget"),
            "xchannelselector" => Some("xChannelSelector"),
            "ychannelselector" => Some("yChannelSelector"),
            "zoomandpan" => Some("zoomAndPan"),
            _ => None,
        };
        if let Some(new_name) = mapped {
            attr.name = std::borrow::Cow::Borrowed(new_name);
        }
    }
}

fn adjust_mathml_attributes(attrs: &mut [Attribute]) {
    for attr in attrs.iter_mut() {
        if attr.name == "definitionurl" {
            attr.name = std::borrow::Cow::Borrowed("definitionURL");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_implicit_html_head_body() {
        let (doc, _errors) = TreeBuilder::parse("<p>Bonjour</p>");
        let printed = doc.pretty_print();
        assert!(printed.contains("<html>"));
        assert!(printed.contains("<head>"));
        assert!(printed.contains("<body>"));
        assert!(printed.contains("<p>\n      \"Bonjour\""));
    }

    #[test]
    fn test_auto_close_p_on_div() {
        let (doc, _) = TreeBuilder::parse("<p>Un<div>Deux</div>");
        let printed = doc.pretty_print();
        assert!(printed.contains("<p>\n      \"Un\"\n    <div>\n      \"Deux\""));
    }

    #[test]
    fn test_rcdata_and_rawtext_in_head() {
        let (doc, _) = TreeBuilder::parse(
            "<!DOCTYPE html><head><title>A &amp; B</title><style>p > a { color: red; }</style></head><body>Ok</body>",
        );
        let printed = doc.pretty_print();
        assert!(printed.contains("<title>\n      \"A & B\""));
        assert!(printed.contains("<style>\n      \"p > a { color: red; }\""));
        assert!(printed.contains("<body>\n    \"Ok\""));
    }

    #[test]
    fn test_adoption_agency_misnested_formatting() {
        let (doc, _) = TreeBuilder::parse("<b>1<i>2</b>3</i>");
        let printed = doc.pretty_print();
        assert!(printed.contains("<b>"));
        assert!(printed.contains("<i>"));
    }

    #[test]
    fn test_table_implicit_tbody() {
        let (doc, _) = TreeBuilder::parse("<table><tr><td>A</td><td>B</td></tr></table>");
        let printed = doc.pretty_print();
        assert!(printed.contains("<tbody>"));
        assert!(printed.contains("<tr>"));
        assert!(printed.contains("<td>"));
    }

    #[test]
    fn test_foster_parenting_in_table() {
        let (doc, _) = TreeBuilder::parse("<table>Avant<tr><td>Cell</td></tr></table>");
        let printed = doc.pretty_print();
        let avant_pos = printed.find("\"Avant\"").unwrap();
        let table_pos = printed.find("<table>").unwrap();
        assert!(avant_pos < table_pos);
    }

    #[test]
    fn test_svg_foreign_content_and_html_breakout() {
        let (doc, _) = TreeBuilder::parse(
            "<svg viewbox=\"0 0 10 10\"><foreignobject><p>Texte</p></foreignobject></svg>",
        );
        let printed = doc.pretty_print();
        assert!(printed.contains("<svg svg"));
        assert!(printed.contains("viewBox=\"0 0 10 10\""));
        assert!(printed.contains("<svg foreignObject>"));
        assert!(printed.contains("<p>\n          \"Texte\""));
    }

    #[test]
    fn test_select_and_template() {
        let (doc, _) = TreeBuilder::parse(
            "<template><tr><td>T</td></tr></template><select><option>1<option>2</select>",
        );
        let printed = doc.pretty_print();
        assert!(printed.contains("<template>"));
        assert!(printed.contains("<select>"));
        assert!(printed.contains("<option>"));
    }

    #[test]
    fn test_fragment_parsing() {
        let (doc, _) = TreeBuilder::parse_fragment("div", Namespace::Html, "<p>Frag</p>");
        let printed = doc.pretty_print();
        assert!(printed.contains("<p>"));
        assert!(printed.contains("\"Frag\""));
    }
}
