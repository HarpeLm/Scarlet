use crate::css::tokenizer::{CssToken, CssTokenizer};
use crate::dom::{Document, NodeData, NodeId};

/// Erreur de syntaxe lors du parsing d'un sélecteur CSS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectorParseError;

/// Spécificité d'un sélecteur CSS `(a, b, c)` :
/// - `a` : nombre de sélecteurs d'ID (`#id`)
/// - `b` : nombre de classes (`.cls`), attributs (`[...]`) et pseudo-classes (`:first-child`)
/// - `c` : nombre de sélecteurs de type (`div`)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Specificity(pub u32, pub u32, pub u32);

impl std::ops::Add for Specificity {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0, self.1 + other.1, self.2 + other.2)
    }
}

/// Combinateur entre deux sélecteurs composés.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    Descendant,      // A B
    Child,           // A > B
    AdjacentSibling, // A + B
    GeneralSibling,  // A ~ B
}

/// Opérateur de correspondance d'un sélecteur d'attribut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrOperator {
    Exists,    // [attr]
    Equals,    // [attr=val]
    Includes,  // [attr~=val]
    DashMatch, // [attr|=val]
    Prefix,    // [attr^=val]
    Suffix,    // [attr$=val]
    Substring, // [attr*=val]
}

/// Motif `An + B` pour `:nth-child` / `:nth-last-child`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NthPattern {
    pub a: i32,
    pub b: i32,
}

impl NthPattern {
    /// Teste si l'indice 1-indexé `index` vérifie `An + B`.
    pub fn matches(self, index: usize) -> bool {
        let idx = index as i32;
        if self.a == 0 {
            idx == self.b
        } else {
            let diff = idx - self.b;
            diff % self.a == 0 && (diff / self.a) >= 0
        }
    }
}

/// État d'interaction dynamique du DOM (`:hover`, `:focus`, `:active`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InteractionState {
    pub hovered: Option<NodeId>,
    pub focused: Option<NodeId>,
    pub active: Option<NodeId>,
}

/// Pseudo-classe CSS3 / Selectors Level 4.
#[derive(Debug, Clone, PartialEq)]
pub enum PseudoClass {
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    Empty,
    Root,
    NthChild(NthPattern),
    NthLastChild(NthPattern),
    NthOfType(NthPattern),
    NthLastOfType(NthPattern),
    Not(SelectorList),
    Is(SelectorList),
    Where(SelectorList),
    Hover,
    Focus,
    Active,
    Checked,
    Disabled,
    Enabled,
    Link,
    Visited,
}

/// Pseudo-élément CSS3 (`::before`, `::after`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PseudoElement {
    Before,
    After,
}

/// Sélecteur simple (un composant élémentaire).
#[derive(Debug, Clone, PartialEq)]
pub enum SimpleSelector {
    Universal,
    Type(String),
    Id(String),
    Class(String),
    Attribute {
        name: String,
        op: AttrOperator,
        value: Option<String>,
        case_insensitive: bool,
    },
    PseudoClass(PseudoClass),
}

/// Sélecteur composé : conjonction de sélecteurs simples s'appliquant au même élément.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CompoundSelector {
    pub parts: Vec<SimpleSelector>,
}

/// Sélecteur complexe : chaîne de `CompoundSelector` reliés par des combinateurs.
#[derive(Debug, Clone, PartialEq)]
pub struct ComplexSelector {
    pub compounds: Vec<CompoundSelector>,
    pub combinators: Vec<Combinator>,
    pub pseudo_element: Option<PseudoElement>,
}

/// Liste de sélecteurs séparés par des virgules (`div, .card > p`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SelectorList {
    pub selectors: Vec<ComplexSelector>,
}

impl SimpleSelector {
    pub fn specificity(&self) -> Specificity {
        match self {
            SimpleSelector::Universal => Specificity(0, 0, 0),
            SimpleSelector::Type(_) => Specificity(0, 0, 1),
            SimpleSelector::Id(_) => Specificity(1, 0, 0),
            SimpleSelector::Class(_) | SimpleSelector::Attribute { .. } => Specificity(0, 1, 0),
            SimpleSelector::PseudoClass(pc) => match pc {
                PseudoClass::Where(_) => Specificity(0, 0, 0),
                PseudoClass::Not(list) | PseudoClass::Is(list) => list
                    .selectors
                    .iter()
                    .map(ComplexSelector::specificity)
                    .max()
                    .unwrap_or_default(),
                _ => Specificity(0, 1, 0),
            },
        }
    }
}

impl CompoundSelector {
    pub fn specificity(&self) -> Specificity {
        self.parts
            .iter()
            .fold(Specificity::default(), |acc, s| acc + s.specificity())
    }

    pub fn matches(&self, doc: &Document, node: NodeId) -> bool {
        self.matches_with_state(doc, node, &InteractionState::default())
    }

    pub fn matches_with_state(
        &self,
        doc: &Document,
        node: NodeId,
        state: &InteractionState,
    ) -> bool {
        let n = doc.get(node);
        let NodeData::Element {
            tag_name,
            attributes,
            ..
        } = &n.data
        else {
            return false;
        };

        self.parts.iter().all(|simple| match simple {
            SimpleSelector::Universal => true,
            SimpleSelector::Type(t) => tag_name.eq_ignore_ascii_case(t),
            SimpleSelector::Id(id) => attributes.iter().any(|a| a.name == "id" && a.value == *id),
            SimpleSelector::Class(cls) => attributes
                .iter()
                .find(|a| a.name == "class")
                .is_some_and(|a| a.value.split_ascii_whitespace().any(|w| w == cls)),
            SimpleSelector::Attribute {
                name,
                op,
                value,
                case_insensitive,
            } => {
                let Some(attr) = attributes
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case(name))
                else {
                    return false;
                };
                match op {
                    AttrOperator::Exists => true,
                    _ => {
                        let Some(expected) = value.as_deref() else {
                            return false;
                        };
                        match_attr_value(&attr.value, expected, *op, *case_insensitive)
                    }
                }
            }
            SimpleSelector::PseudoClass(pc) => match_pseudo_class(doc, node, pc, state),
        })
    }
}

impl ComplexSelector {
    pub fn specificity(&self) -> Specificity {
        let base = self
            .compounds
            .iter()
            .fold(Specificity::default(), |acc, c| acc + c.specificity());
        if self.pseudo_element.is_some() {
            base + Specificity(0, 0, 1)
        } else {
            base
        }
    }

    /// Vérifie de droite à gauche si le sélecteur complexe correspond à `node` (hors pseudo-élément).
    pub fn matches(&self, doc: &Document, node: NodeId) -> bool {
        if self.pseudo_element.is_some() || self.compounds.is_empty() {
            return false;
        }
        self.matches_at(
            doc,
            node,
            self.compounds.len() - 1,
            &InteractionState::default(),
        )
    }

    pub fn matches_for_pseudo(
        &self,
        doc: &Document,
        node: NodeId,
        pseudo: Option<PseudoElement>,
    ) -> bool {
        self.matches_for_pseudo_with_state(doc, node, pseudo, &InteractionState::default())
    }

    pub fn matches_for_pseudo_with_state(
        &self,
        doc: &Document,
        node: NodeId,
        pseudo: Option<PseudoElement>,
        state: &InteractionState,
    ) -> bool {
        if self.pseudo_element != pseudo || self.compounds.is_empty() {
            return false;
        }
        self.matches_at(doc, node, self.compounds.len() - 1, state)
    }

    fn matches_at(
        &self,
        doc: &Document,
        node: NodeId,
        idx: usize,
        state: &InteractionState,
    ) -> bool {
        if !self.compounds[idx].matches_with_state(doc, node, state) {
            return false;
        }
        if idx == 0 {
            return true;
        }
        let comb = self.combinators[idx - 1];
        match comb {
            Combinator::Child => {
                let Some(parent) = parent_element(doc, node) else {
                    return false;
                };
                self.matches_at(doc, parent, idx - 1, state)
            }
            Combinator::Descendant => {
                let mut curr = parent_element(doc, node);
                while let Some(anc) = curr {
                    if self.matches_at(doc, anc, idx - 1, state) {
                        return true;
                    }
                    curr = parent_element(doc, anc);
                }
                false
            }
            Combinator::AdjacentSibling => {
                let Some(prev) = prev_element_sibling(doc, node) else {
                    return false;
                };
                self.matches_at(doc, prev, idx - 1, state)
            }
            Combinator::GeneralSibling => {
                let mut curr = prev_element_sibling(doc, node);
                while let Some(sib) = curr {
                    if self.matches_at(doc, sib, idx - 1, state) {
                        return true;
                    }
                    curr = prev_element_sibling(doc, sib);
                }
                false
            }
        }
    }
}

impl SelectorList {
    /// Retourne `true` si au moins un sélecteur de la liste correspond à `node`.
    pub fn matches(&self, doc: &Document, node: NodeId) -> bool {
        self.selectors.iter().any(|s| s.matches(doc, node))
    }

    /// Retourne la plus grande spécificité parmi les sélecteurs qui correspondent à `node`.
    pub fn max_matching_specificity(&self, doc: &Document, node: NodeId) -> Option<Specificity> {
        self.max_matching_specificity_for_pseudo(doc, node, None)
    }

    pub fn max_matching_specificity_for_pseudo(
        &self,
        doc: &Document,
        node: NodeId,
        pseudo: Option<PseudoElement>,
    ) -> Option<Specificity> {
        self.max_matching_specificity_with_state(doc, node, pseudo, &InteractionState::default())
    }

    pub fn max_matching_specificity_with_state(
        &self,
        doc: &Document,
        node: NodeId,
        pseudo: Option<PseudoElement>,
        state: &InteractionState,
    ) -> Option<Specificity> {
        self.selectors
            .iter()
            .filter(|s| s.matches_for_pseudo_with_state(doc, node, pseudo, state))
            .map(ComplexSelector::specificity)
            .max()
    }

    pub fn matches_with_state(
        &self,
        doc: &Document,
        node: NodeId,
        state: &InteractionState,
    ) -> bool {
        self.selectors
            .iter()
            .any(|s| s.matches_for_pseudo_with_state(doc, node, None, state))
    }
}

fn match_attr_value(actual: &str, expected: &str, op: AttrOperator, ci: bool) -> bool {
    let eq = |a: &str, b: &str| {
        if ci {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };
    match op {
        AttrOperator::Exists => true,
        AttrOperator::Equals => eq(actual, expected),
        AttrOperator::Includes => {
            !expected.is_empty()
                && !expected.chars().any(char::is_whitespace)
                && actual.split_ascii_whitespace().any(|w| eq(w, expected))
        }
        AttrOperator::DashMatch => {
            if eq(actual, expected) {
                return true;
            }
            if actual.len() > expected.len() && actual.as_bytes().get(expected.len()) == Some(&b'-')
            {
                eq(&actual[..expected.len()], expected)
            } else {
                false
            }
        }
        AttrOperator::Prefix => {
            !expected.is_empty()
                && actual.len() >= expected.len()
                && actual.is_char_boundary(expected.len())
                && eq(&actual[..expected.len()], expected)
        }
        AttrOperator::Suffix => {
            if expected.is_empty() || actual.len() < expected.len() {
                return false;
            }
            let start = actual.len() - expected.len();
            actual.is_char_boundary(start) && eq(&actual[start..], expected)
        }
        AttrOperator::Substring => {
            if expected.is_empty() {
                return false;
            }
            if ci {
                actual
                    .to_ascii_lowercase()
                    .contains(&expected.to_ascii_lowercase())
            } else {
                actual.contains(expected)
            }
        }
    }
}

#[inline]
fn is_element(doc: &Document, id: NodeId) -> bool {
    matches!(doc.get(id).data, NodeData::Element { .. })
}

#[inline]
fn parent_element(doc: &Document, id: NodeId) -> Option<NodeId> {
    let p = doc.get(id).parent?;
    is_element(doc, p).then_some(p)
}

fn prev_element_sibling(doc: &Document, id: NodeId) -> Option<NodeId> {
    let mut curr = doc.get(id).prev_sibling;
    while let Some(c) = curr {
        if is_element(doc, c) {
            return Some(c);
        }
        curr = doc.get(c).prev_sibling;
    }
    None
}

fn next_element_sibling(doc: &Document, id: NodeId) -> Option<NodeId> {
    let mut curr = doc.get(id).next_sibling;
    while let Some(c) = curr {
        if is_element(doc, c) {
            return Some(c);
        }
        curr = doc.get(c).next_sibling;
    }
    None
}

fn element_index_from_start(doc: &Document, id: NodeId) -> Option<usize> {
    parent_element(doc, id)?;
    let mut count = 1usize;
    let mut curr = prev_element_sibling(doc, id);
    while let Some(prev) = curr {
        count += 1;
        curr = prev_element_sibling(doc, prev);
    }
    Some(count)
}

fn element_index_from_end(doc: &Document, id: NodeId) -> Option<usize> {
    parent_element(doc, id)?;
    let mut count = 1usize;
    let mut curr = next_element_sibling(doc, id);
    while let Some(next) = curr {
        count += 1;
        curr = next_element_sibling(doc, next);
    }
    Some(count)
}

fn of_type_index_from_start(doc: &Document, id: NodeId) -> Option<usize> {
    parent_element(doc, id)?;
    let target_tag = doc.get(id).tag_name()?;
    let mut count = 1usize;
    let mut curr = prev_element_sibling(doc, id);
    while let Some(prev) = curr {
        if doc
            .get(prev)
            .tag_name()
            .is_some_and(|t| t.eq_ignore_ascii_case(target_tag))
        {
            count += 1;
        }
        curr = prev_element_sibling(doc, prev);
    }
    Some(count)
}

fn of_type_index_from_end(doc: &Document, id: NodeId) -> Option<usize> {
    parent_element(doc, id)?;
    let target_tag = doc.get(id).tag_name()?;
    let mut count = 1usize;
    let mut curr = next_element_sibling(doc, id);
    while let Some(next) = curr {
        if doc
            .get(next)
            .tag_name()
            .is_some_and(|t| t.eq_ignore_ascii_case(target_tag))
        {
            count += 1;
        }
        curr = next_element_sibling(doc, next);
    }
    Some(count)
}

fn has_same_type_prev(doc: &Document, id: NodeId) -> bool {
    let Some(target_tag) = doc.get(id).tag_name() else {
        return false;
    };
    let mut curr = prev_element_sibling(doc, id);
    while let Some(prev) = curr {
        if doc
            .get(prev)
            .tag_name()
            .is_some_and(|t| t.eq_ignore_ascii_case(target_tag))
        {
            return true;
        }
        curr = prev_element_sibling(doc, prev);
    }
    false
}

fn has_same_type_next(doc: &Document, id: NodeId) -> bool {
    let Some(target_tag) = doc.get(id).tag_name() else {
        return false;
    };
    let mut curr = next_element_sibling(doc, id);
    while let Some(next) = curr {
        if doc
            .get(next)
            .tag_name()
            .is_some_and(|t| t.eq_ignore_ascii_case(target_tag))
        {
            return true;
        }
        curr = next_element_sibling(doc, next);
    }
    false
}

fn match_pseudo_class(
    doc: &Document,
    node: NodeId,
    pc: &PseudoClass,
    state: &InteractionState,
) -> bool {
    match pc {
        PseudoClass::FirstChild => {
            parent_element(doc, node).is_some() && prev_element_sibling(doc, node).is_none()
        }
        PseudoClass::LastChild => {
            parent_element(doc, node).is_some() && next_element_sibling(doc, node).is_none()
        }
        PseudoClass::OnlyChild => {
            parent_element(doc, node).is_some()
                && prev_element_sibling(doc, node).is_none()
                && next_element_sibling(doc, node).is_none()
        }
        PseudoClass::FirstOfType => {
            parent_element(doc, node).is_some() && !has_same_type_prev(doc, node)
        }
        PseudoClass::LastOfType => {
            parent_element(doc, node).is_some() && !has_same_type_next(doc, node)
        }
        PseudoClass::OnlyOfType => {
            parent_element(doc, node).is_some()
                && !has_same_type_prev(doc, node)
                && !has_same_type_next(doc, node)
        }
        PseudoClass::Empty => !doc.children(node).any(|child| match doc.get(child).data {
            NodeData::Element { .. } => true,
            NodeData::Text(span) => !doc.text_slice(span).is_empty(),
            _ => false,
        }),
        PseudoClass::Root => {
            let Some(p) = doc.get(node).parent else {
                return false;
            };
            matches!(doc.get(p).data, NodeData::Document) && is_element(doc, node)
        }
        PseudoClass::NthChild(pat) => {
            element_index_from_start(doc, node).is_some_and(|i| pat.matches(i))
        }
        PseudoClass::NthLastChild(pat) => {
            element_index_from_end(doc, node).is_some_and(|i| pat.matches(i))
        }
        PseudoClass::NthOfType(pat) => {
            of_type_index_from_start(doc, node).is_some_and(|i| pat.matches(i))
        }
        PseudoClass::NthLastOfType(pat) => {
            of_type_index_from_end(doc, node).is_some_and(|i| pat.matches(i))
        }
        PseudoClass::Not(list) => !list.matches_with_state(doc, node, state),
        PseudoClass::Is(list) | PseudoClass::Where(list) => {
            list.matches_with_state(doc, node, state)
        }
        PseudoClass::Link => {
            let n = doc.get(node);
            matches!(n.tag_name(), Some("a" | "area")) && n.get_attribute("href").is_some()
        }
        PseudoClass::Hover => state.hovered == Some(node),
        PseudoClass::Focus => state.focused == Some(node),
        PseudoClass::Active => state.active == Some(node),
        PseudoClass::Checked => doc.get(node).get_attribute("checked").is_some(),
        PseudoClass::Disabled => doc.get(node).get_attribute("disabled").is_some(),
        PseudoClass::Enabled => {
            let n = doc.get(node);
            matches!(
                n.tag_name(),
                Some("button" | "input" | "select" | "textarea" | "option")
            ) && n.get_attribute("disabled").is_none()
        }
        PseudoClass::Visited => false,
    }
}

/// Parse une chaîne brute en `SelectorList`.
pub fn parse_selector_str(input: &str) -> Result<SelectorList, SelectorParseError> {
    let tokens = CssTokenizer::tokenize(input);
    parse_selector_list(&tokens)
}

/// Parse une tranche de `CssToken` en `SelectorList`.
pub fn parse_selector_list(tokens: &[CssToken]) -> Result<SelectorList, SelectorParseError> {
    let mut parser = SelectorParser { tokens, pos: 0 };
    parser.parse_list().map_err(|()| SelectorParseError)
}

struct SelectorParser<'a> {
    tokens: &'a [CssToken],
    pos: usize,
}

impl<'a> SelectorParser<'a> {
    fn peek(&self) -> Option<&CssToken> {
        self.tokens.get(self.pos)
    }

    fn consume(&mut self) -> Option<&CssToken> {
        let t = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(t)
    }

    fn skip_whitespace(&mut self) -> bool {
        let mut skipped = false;
        while matches!(self.peek(), Some(CssToken::Whitespace)) {
            self.pos += 1;
            skipped = true;
        }
        skipped
    }

    fn parse_list(&mut self) -> Result<SelectorList, ()> {
        let mut selectors = Vec::new();
        loop {
            self.skip_whitespace();
            if self.peek().is_none() {
                break;
            }
            let sel = self.parse_complex()?;
            selectors.push(sel);
            self.skip_whitespace();
            match self.peek() {
                Some(CssToken::Comma) => {
                    self.pos += 1;
                    self.skip_whitespace();
                    if self.peek().is_none() {
                        return Err(());
                    }
                }
                None => break,
                _ => return Err(()),
            }
        }
        if selectors.is_empty() {
            Err(())
        } else {
            Ok(SelectorList { selectors })
        }
    }

    fn parse_complex(&mut self) -> Result<ComplexSelector, ()> {
        let (first, mut pseudo_element) = self.parse_compound_with_pseudo()?;
        let mut compounds = vec![first];
        let mut combinators = Vec::new();

        loop {
            let had_ws = self.skip_whitespace();
            match self.peek() {
                None | Some(CssToken::Comma) => break,
                Some(CssToken::Delim('>')) => {
                    if pseudo_element.is_some() {
                        return Err(());
                    }
                    self.pos += 1;
                    self.skip_whitespace();
                    combinators.push(Combinator::Child);
                    let (c, pe) = self.parse_compound_with_pseudo()?;
                    pseudo_element = pe;
                    compounds.push(c);
                }
                Some(CssToken::Delim('+')) => {
                    if pseudo_element.is_some() {
                        return Err(());
                    }
                    self.pos += 1;
                    self.skip_whitespace();
                    combinators.push(Combinator::AdjacentSibling);
                    let (c, pe) = self.parse_compound_with_pseudo()?;
                    pseudo_element = pe;
                    compounds.push(c);
                }
                Some(CssToken::Delim('~')) => {
                    if pseudo_element.is_some() {
                        return Err(());
                    }
                    self.pos += 1;
                    self.skip_whitespace();
                    combinators.push(Combinator::GeneralSibling);
                    let (c, pe) = self.parse_compound_with_pseudo()?;
                    pseudo_element = pe;
                    compounds.push(c);
                }
                Some(_) if had_ws => {
                    if pseudo_element.is_some() {
                        return Err(());
                    }
                    combinators.push(Combinator::Descendant);
                    let (c, pe) = self.parse_compound_with_pseudo()?;
                    pseudo_element = pe;
                    compounds.push(c);
                }
                Some(_) => return Err(()),
            }
        }

        Ok(ComplexSelector {
            compounds,
            combinators,
            pseudo_element,
        })
    }

    fn parse_compound_with_pseudo(
        &mut self,
    ) -> Result<(CompoundSelector, Option<PseudoElement>), ()> {
        let mut parts = Vec::new();
        let mut pseudo_element = None;

        match self.peek() {
            Some(CssToken::Delim('*')) => {
                self.pos += 1;
                parts.push(SimpleSelector::Universal);
            }
            Some(CssToken::Ident(name)) => {
                parts.push(SimpleSelector::Type(name.clone()));
                self.pos += 1;
            }
            _ => {}
        }

        loop {
            match self.peek() {
                Some(CssToken::Hash { value, is_id: true }) => {
                    parts.push(SimpleSelector::Id(value.clone()));
                    self.pos += 1;
                }
                Some(CssToken::Delim('.')) => {
                    self.pos += 1;
                    let Some(CssToken::Ident(cls)) = self.consume() else {
                        return Err(());
                    };
                    parts.push(SimpleSelector::Class(cls.clone()));
                }
                Some(CssToken::LeftBracket) => {
                    parts.push(self.parse_attribute()?);
                }
                Some(CssToken::Colon) => {
                    if matches!(self.tokens.get(self.pos + 1), Some(CssToken::Colon)) {
                        self.pos += 2;
                        let Some(CssToken::Ident(name)) = self.consume() else {
                            return Err(());
                        };
                        pseudo_element = Some(match name.to_ascii_lowercase().as_str() {
                            "before" => PseudoElement::Before,
                            "after" => PseudoElement::After,
                            _ => return Err(()),
                        });
                    } else if let Some(CssToken::Ident(name)) = self.tokens.get(self.pos + 1)
                        && matches!(name.to_ascii_lowercase().as_str(), "before" | "after")
                    {
                        let pe = if name.eq_ignore_ascii_case("before") {
                            PseudoElement::Before
                        } else {
                            PseudoElement::After
                        };
                        self.pos += 2;
                        pseudo_element = Some(pe);
                    } else {
                        parts.push(self.parse_pseudo_class()?);
                    }
                }
                _ => break,
            }
        }

        if parts.is_empty() && pseudo_element.is_none() {
            Err(())
        } else {
            Ok((CompoundSelector { parts }, pseudo_element))
        }
    }

    fn parse_attribute(&mut self) -> Result<SimpleSelector, ()> {
        if !matches!(self.consume(), Some(CssToken::LeftBracket)) {
            return Err(());
        }
        self.skip_whitespace();
        let Some(CssToken::Ident(name)) = self.consume().cloned() else {
            return Err(());
        };
        self.skip_whitespace();

        if matches!(self.peek(), Some(CssToken::RightBracket)) {
            self.pos += 1;
            return Ok(SimpleSelector::Attribute {
                name,
                op: AttrOperator::Exists,
                value: None,
                case_insensitive: false,
            });
        }

        let op = match self.consume().cloned() {
            Some(CssToken::Delim('=')) => AttrOperator::Equals,
            Some(CssToken::Delim(c)) if matches!(c, '~' | '|' | '^' | '$' | '*') => {
                if !matches!(self.consume(), Some(CssToken::Delim('='))) {
                    return Err(());
                }
                match c {
                    '~' => AttrOperator::Includes,
                    '|' => AttrOperator::DashMatch,
                    '^' => AttrOperator::Prefix,
                    '$' => AttrOperator::Suffix,
                    '*' => AttrOperator::Substring,
                    _ => unreachable!(),
                }
            }
            _ => return Err(()),
        };

        self.skip_whitespace();
        let value = match self.consume() {
            Some(CssToken::String(s)) | Some(CssToken::Ident(s)) => s.clone(),
            _ => return Err(()),
        };
        self.skip_whitespace();

        let mut case_insensitive = false;
        if let Some(CssToken::Ident(flag)) = self.peek() {
            if flag.eq_ignore_ascii_case("i") {
                case_insensitive = true;
                self.pos += 1;
                self.skip_whitespace();
            } else if flag.eq_ignore_ascii_case("s") {
                self.pos += 1;
                self.skip_whitespace();
            }
        }

        if !matches!(self.consume(), Some(CssToken::RightBracket)) {
            return Err(());
        }

        Ok(SimpleSelector::Attribute {
            name,
            op,
            value: Some(value),
            case_insensitive,
        })
    }

    fn parse_pseudo_class(&mut self) -> Result<SimpleSelector, ()> {
        if !matches!(self.consume(), Some(CssToken::Colon)) {
            return Err(());
        }
        // Tolérer les pseudo-éléments `::before` sans faire échouer toute la règle
        if matches!(self.peek(), Some(CssToken::Colon)) {
            return Err(());
        }

        match self.consume().cloned() {
            Some(CssToken::Ident(name)) => {
                let pc = match name.to_ascii_lowercase().as_str() {
                    "first-child" => PseudoClass::FirstChild,
                    "last-child" => PseudoClass::LastChild,
                    "only-child" => PseudoClass::OnlyChild,
                    "first-of-type" => PseudoClass::FirstOfType,
                    "last-of-type" => PseudoClass::LastOfType,
                    "only-of-type" => PseudoClass::OnlyOfType,
                    "empty" => PseudoClass::Empty,
                    "root" => PseudoClass::Root,
                    "hover" => PseudoClass::Hover,
                    "focus" => PseudoClass::Focus,
                    "active" => PseudoClass::Active,
                    "checked" => PseudoClass::Checked,
                    "disabled" => PseudoClass::Disabled,
                    "enabled" => PseudoClass::Enabled,
                    "link" => PseudoClass::Link,
                    "visited" => PseudoClass::Visited,
                    _ => return Err(()),
                };
                Ok(SimpleSelector::PseudoClass(pc))
            }
            Some(CssToken::Function(name)) => {
                let inner = self.collect_until_matching_paren()?;
                match name.to_ascii_lowercase().as_str() {
                    "nth-child" => {
                        let pat = parse_nth_pattern(&inner)?;
                        Ok(SimpleSelector::PseudoClass(PseudoClass::NthChild(pat)))
                    }
                    "nth-last-child" => {
                        let pat = parse_nth_pattern(&inner)?;
                        Ok(SimpleSelector::PseudoClass(PseudoClass::NthLastChild(pat)))
                    }
                    "nth-of-type" => {
                        let pat = parse_nth_pattern(&inner)?;
                        Ok(SimpleSelector::PseudoClass(PseudoClass::NthOfType(pat)))
                    }
                    "nth-last-of-type" => {
                        let pat = parse_nth_pattern(&inner)?;
                        Ok(SimpleSelector::PseudoClass(PseudoClass::NthLastOfType(pat)))
                    }
                    "not" => {
                        let list = parse_selector_list(&inner).map_err(|_| ())?;
                        Ok(SimpleSelector::PseudoClass(PseudoClass::Not(list)))
                    }
                    "is" => {
                        let list = parse_selector_list(&inner).map_err(|_| ())?;
                        Ok(SimpleSelector::PseudoClass(PseudoClass::Is(list)))
                    }
                    "where" => {
                        let list = parse_selector_list(&inner).map_err(|_| ())?;
                        Ok(SimpleSelector::PseudoClass(PseudoClass::Where(list)))
                    }
                    _ => Err(()),
                }
            }
            _ => Err(()),
        }
    }

    fn collect_until_matching_paren(&mut self) -> Result<Vec<CssToken>, ()> {
        let mut depth = 1usize;
        let mut inner = Vec::new();
        while let Some(tok) = self.consume() {
            match tok {
                CssToken::Function(_) | CssToken::LeftParen => {
                    depth += 1;
                    inner.push(tok.clone());
                }
                CssToken::RightParen => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(inner);
                    }
                    inner.push(CssToken::RightParen);
                }
                other => inner.push(other.clone()),
            }
        }
        Err(())
    }
}

fn parse_nth_pattern(tokens: &[CssToken]) -> Result<NthPattern, ()> {
    let start = tokens
        .iter()
        .position(|t| !matches!(t, CssToken::Whitespace))
        .unwrap_or(tokens.len());
    let end = tokens
        .iter()
        .rposition(|t| !matches!(t, CssToken::Whitespace))
        .map_or(start, |i| i + 1);
    let toks = &tokens[start..end];
    if toks.is_empty() {
        return Err(());
    }

    let parse_unsigned_digits = |s: &str| -> Result<i32, ()> {
        if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
            s.parse::<i32>().map_err(|_| ())
        } else {
            Err(())
        }
    };

    let parse_b_tail = |tail: &[CssToken]| -> Result<i32, ()> {
        let mut i = 0;
        while matches!(tail.get(i), Some(CssToken::Whitespace)) {
            i += 1;
        }
        if i >= tail.len() {
            return Ok(0);
        }
        match &tail[i] {
            CssToken::Delim(sign @ ('+' | '-')) => {
                i += 1;
                while matches!(tail.get(i), Some(CssToken::Whitespace)) {
                    i += 1;
                }
                if i + 1 != tail.len() {
                    return Err(());
                }
                match &tail[i] {
                    CssToken::Number {
                        value,
                        is_integer: true,
                    } if *value >= 0.0 => {
                        let n = *value as i32;
                        Ok(if *sign == '-' { -n } else { n })
                    }
                    _ => Err(()),
                }
            }
            CssToken::Number {
                value,
                is_integer: true,
            } if i + 1 == tail.len() => Ok(*value as i32),
            _ => Err(()),
        }
    };

    let parse_n_tail_ident =
        |a: i32, ident_lower: &str, rest: &[CssToken]| -> Result<NthPattern, ()> {
            if ident_lower == "n" || ident_lower == "-n" {
                let b = parse_b_tail(rest)?;
                Ok(NthPattern { a, b })
            } else if ident_lower == "n-" || ident_lower == "-n-" {
                let mut i = 0;
                while matches!(rest.get(i), Some(CssToken::Whitespace)) {
                    i += 1;
                }
                if i + 1 != rest.len() {
                    return Err(());
                }
                match &rest[i] {
                    CssToken::Number {
                        value,
                        is_integer: true,
                    } if *value >= 0.0 => Ok(NthPattern {
                        a,
                        b: -(*value as i32),
                    }),
                    _ => Err(()),
                }
            } else if let Some(digits) = ident_lower
                .strip_prefix("-n-")
                .or_else(|| ident_lower.strip_prefix("n-"))
            {
                if !rest.is_empty() {
                    return Err(());
                }
                let b = -parse_unsigned_digits(digits)?;
                Ok(NthPattern { a, b })
            } else {
                Err(())
            }
        };

    match &toks[0] {
        CssToken::Ident(s) => {
            let lower = s.to_ascii_lowercase();
            if toks.len() == 1 {
                if lower == "odd" {
                    return Ok(NthPattern { a: 2, b: 1 });
                }
                if lower == "even" {
                    return Ok(NthPattern { a: 2, b: 0 });
                }
            }
            if lower.starts_with('n') {
                parse_n_tail_ident(1, &lower, &toks[1..])
            } else if lower.starts_with("-n") {
                parse_n_tail_ident(-1, &lower, &toks[1..])
            } else {
                Err(())
            }
        }
        CssToken::Delim('+') => match toks.get(1) {
            Some(CssToken::Ident(s)) => {
                let lower = s.to_ascii_lowercase();
                if lower.starts_with('n') {
                    parse_n_tail_ident(1, &lower, &toks[2..])
                } else {
                    Err(())
                }
            }
            _ => Err(()),
        },
        CssToken::Number {
            value,
            is_integer: true,
        } if toks.len() == 1 => Ok(NthPattern {
            a: 0,
            b: *value as i32,
        }),
        CssToken::Dimension {
            value,
            is_integer: true,
            unit,
        } => {
            let a = *value as i32;
            let lower = unit.to_ascii_lowercase();
            if lower.starts_with('n') {
                parse_n_tail_ident(a, &lower, &toks[1..])
            } else {
                Err(())
            }
        }
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_html;

    #[test]
    fn matches_combinators_attributes_and_pseudo_classes() {
        let (doc, _) = parse_html(
            r#"<!DOCTYPE html>
            <html>
              <body>
                <div id="app" class="card primary">
                  <h1>Title</h1>
                  <p data-kind="intro">First</p>
                  <p class="note">Second</p>
                  <a href="https://scarlet.dev">Link</a>
                  <span class="empty"></span>
                </div>
              </body>
            </html>"#,
        );

        let find_by_tag = |tag: &str| -> NodeId {
            let mut stack = vec![doc.root];
            while let Some(id) = stack.pop() {
                if doc.get(id).tag_name() == Some(tag) {
                    return id;
                }
                let children: Vec<_> = doc.children(id).collect();
                for c in children.into_iter().rev() {
                    stack.push(c);
                }
            }
            panic!("missing tag {tag}");
        };

        let html_id = find_by_tag("html");
        let h1_id = find_by_tag("h1");
        let a_id = find_by_tag("a");
        let span_id = find_by_tag("span");

        assert!(parse_selector_str(":root").unwrap().matches(&doc, html_id));
        assert!(
            parse_selector_str("#app > h1:first-child")
                .unwrap()
                .matches(&doc, h1_id)
        );
        assert!(
            parse_selector_str("div.card a[href^=\"https\"]")
                .unwrap()
                .matches(&doc, a_id)
        );
        assert!(
            parse_selector_str("span:empty:last-child")
                .unwrap()
                .matches(&doc, span_id)
        );
        assert!(
            parse_selector_str("#app > :nth-child(2n+1)")
                .unwrap()
                .matches(&doc, h1_id)
        );
        assert!(
            !parse_selector_str("#app > :not(h1)")
                .unwrap()
                .matches(&doc, h1_id)
        );
    }

    #[test]
    fn computes_specificity_correctly() {
        let sel = parse_selector_str("div#main.card[data-x]:not(.hidden)").unwrap();
        assert_eq!(sel.selectors[0].specificity(), Specificity(1, 3, 1));

        let where_sel = parse_selector_str(":where(#main.card)").unwrap();
        assert_eq!(where_sel.selectors[0].specificity(), Specificity(0, 0, 0));
    }
}
