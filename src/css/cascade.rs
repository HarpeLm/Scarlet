use std::collections::HashMap;
use std::sync::OnceLock;

use crate::css::parser::{
    AtRuleBlock, Color, CssRule, CssValue, Declaration, LengthUnit, Stylesheet,
    extract_document_styles, parse_stylesheet, parse_value_tokens,
};
use crate::css::selector::{InteractionState, PseudoElement, Specificity};
use crate::css::style::{
    AlignItems, AnimationSpec, BackgroundImage, BorderSide, BorderStyle, BoxShadow, BoxSizing,
    ComputedStyle, Cursor, Dimension, Display, EdgeSizes, FlexDirection, FlexWrap, FontFaceRule,
    FontStyle, FontWeight, GridPlacement, GridTrack, JustifyContent, KeyframesRule, Overflow,
    Position, TextAlign, TextDecoration, TextTransform, TransformOp, TransitionSpec, Visibility,
    WhiteSpace,
};
use crate::css::tokenizer::CssToken;
use crate::dom::{Document, NodeData, NodeId};

/// Dimensions du viewport utilisées pour résoudre `vw`, `vh`, `vmin`, `vmax` et `@media`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub width: f64,
    pub height: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 720.0,
        }
    }
}

/// Contexte complet d'évaluation des styles (viewport + interactions + thème).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StyleContext {
    pub viewport: Viewport,
    pub interaction: InteractionState,
    pub dark_mode: bool,
}

/// Arbre de styles calculés indexé en O(1) par `NodeId` (y compris `::before`, `::after`, `@keyframes`, `@font-face`).
#[derive(Debug, Clone)]
pub struct StyledTree {
    styles: Vec<Option<ComputedStyle>>,
    before_styles: Vec<Option<ComputedStyle>>,
    after_styles: Vec<Option<ComputedStyle>>,
    pub keyframes: HashMap<String, KeyframesRule>,
    pub font_faces: Vec<FontFaceRule>,
}

impl StyledTree {
    /// Retourne le `ComputedStyle` calculé pour `node_id`.
    #[inline]
    pub fn style(&self, node_id: NodeId) -> Option<&ComputedStyle> {
        self.styles.get(node_id.0).and_then(Option::as_ref)
    }

    /// Retourne le `ComputedStyle` du pseudo-élément `::before` s'il existe.
    #[inline]
    pub fn before_style(&self, node_id: NodeId) -> Option<&ComputedStyle> {
        self.before_styles.get(node_id.0).and_then(Option::as_ref)
    }

    /// Retourne le `ComputedStyle` du pseudo-élément `::after` s'il existe.
    #[inline]
    pub fn after_style(&self, node_id: NodeId) -> Option<&ComputedStyle> {
        self.after_styles.get(node_id.0).and_then(Option::as_ref)
    }

    fn set_style(&mut self, node_id: NodeId, style: ComputedStyle) {
        if node_id.0 >= self.styles.len() {
            self.styles.resize(node_id.0 + 1, None);
        }
        self.styles[node_id.0] = Some(style);
    }

    fn set_pseudo_style(&mut self, node_id: NodeId, pseudo: PseudoElement, style: ComputedStyle) {
        let target = match pseudo {
            PseudoElement::Before => &mut self.before_styles,
            PseudoElement::After => &mut self.after_styles,
        };
        if node_id.0 >= target.len() {
            target.resize(node_id.0 + 1, None);
        }
        target[node_id.0] = Some(style);
    }
}

/// Feuille de style User-Agent HTML5 par défaut (compilée une seule fois).
pub fn ua_stylesheet() -> &'static Stylesheet {
    static UA: OnceLock<Stylesheet> = OnceLock::new();
    UA.get_or_init(|| {
        parse_stylesheet(
            r#"
            head, script, style, title, meta, link, base, template, datalist {
                display: none;
            }
            html, body, div, p, section, article, header, footer, main, nav, aside,
            ul, ol, li, blockquote, pre, figure, figcaption, form, fieldset, hr,
            h1, h2, h3, h4, h5, h6 {
                display: block;
            }
            h1 { font-size: 2em; font-weight: bold; margin: 0.67em 0; }
            h2 { font-size: 1.5em; font-weight: bold; margin: 0.83em 0; }
            h3 { font-size: 1.17em; font-weight: bold; margin: 1em 0; }
            h4 { font-size: 1em; font-weight: bold; margin: 1.33em 0; }
            h5 { font-size: 0.83em; font-weight: bold; margin: 1.67em 0; }
            h6 { font-size: 0.67em; font-weight: bold; margin: 2.33em 0; }
            p, ul, ol, blockquote, pre { margin: 1em 0; }
            body { margin: 8px; }
            b, strong { font-weight: bold; }
            i, em, cite, dfn, var { font-style: italic; }
            a { color: #0000ee; }
            "#,
        )
    })
}

/// Calcule le `StyledTree` complet d'un `Document` pour un viewport donné.
pub fn compute_styles(doc: &Document, viewport: Viewport) -> StyledTree {
    compute_styles_with_sheets(doc, &[], viewport)
}

/// Calcule le `StyledTree` en incluant des feuilles de style externes supplémentaires.
pub fn compute_styles_with_sheets(
    doc: &Document,
    extra_sheets: &[Stylesheet],
    viewport: Viewport,
) -> StyledTree {
    let ctx = StyleContext {
        viewport,
        interaction: InteractionState::default(),
        dark_mode: false,
    };
    compute_styles_with_context(doc, extra_sheets, &ctx)
}

/// Calcule le `StyledTree` avec contexte d'interaction (`:hover`, `:focus`, `:active`) et thème (`prefers-color-scheme`).
pub fn compute_styles_with_context(
    doc: &Document,
    extra_sheets: &[Stylesheet],
    ctx: &StyleContext,
) -> StyledTree {
    let doc_styles = extract_document_styles(doc);

    let mut author_rules = Vec::new();
    let mut source_order = 0usize;
    let mut keyframes = HashMap::new();
    let mut font_faces = Vec::new();

    for sheet in extra_sheets.iter().chain(doc_styles.stylesheets.iter()) {
        collect_applicable_rules(
            &sheet.rules,
            ctx,
            &mut author_rules,
            &mut source_order,
            &mut keyframes,
            &mut font_faces,
        );
    }

    let mut ua_rules = Vec::new();
    let mut ua_order = 0usize;
    let mut ua_kf = HashMap::new();
    let mut ua_ff = Vec::new();
    collect_applicable_rules(
        &ua_stylesheet().rules,
        ctx,
        &mut ua_rules,
        &mut ua_order,
        &mut ua_kf,
        &mut ua_ff,
    );

    let mut tree = StyledTree {
        styles: Vec::new(),
        before_styles: Vec::new(),
        after_styles: Vec::new(),
        keyframes,
        font_faces,
    };
    let root_default = ComputedStyle::initial();
    compute_node_recursive(
        doc,
        doc.root,
        &root_default,
        root_default.font_size,
        &ua_rules,
        &author_rules,
        &doc_styles.inline_styles,
        ctx,
        &mut tree,
    );
    tree
}

struct IndexedRule<'a> {
    rule: &'a crate::css::parser::StyleRule,
    order: usize,
}

fn collect_applicable_rules<'a>(
    rules: &'a [CssRule],
    ctx: &StyleContext,
    out: &mut Vec<IndexedRule<'a>>,
    order: &mut usize,
    keyframes: &mut HashMap<String, KeyframesRule>,
    font_faces: &mut Vec<FontFaceRule>,
) {
    for rule in rules {
        match rule {
            CssRule::Style(style_rule) => {
                out.push(IndexedRule {
                    rule: style_rule,
                    order: *order,
                });
                *order += 1;
            }
            CssRule::At(at_rule) => match at_rule.name.as_str() {
                "media" => {
                    if media_matches(&at_rule.prelude, ctx)
                        && let Some(AtRuleBlock::Rules(sub_rules)) = &at_rule.block
                    {
                        collect_applicable_rules(sub_rules, ctx, out, order, keyframes, font_faces);
                    }
                }
                "keyframes" | "-webkit-keyframes" => {
                    if let Some(CssToken::Ident(name)) = at_rule.prelude.first()
                        && let Some(AtRuleBlock::Raw(raw_toks)) = &at_rule.block
                    {
                        let kf = parse_keyframes(name, raw_toks);
                        keyframes.insert(name.clone(), kf);
                    }
                }
                "font-face" => {
                    if let Some(AtRuleBlock::Declarations(decls)) = &at_rule.block {
                        font_faces.push(parse_font_face(decls));
                    }
                }
                _ => {}
            },
        }
    }
}

fn parse_keyframes(name: &str, tokens: &[CssToken]) -> KeyframesRule {
    let mut stops = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let stop_pct = match &tokens[i] {
            CssToken::Ident(k) if k.eq_ignore_ascii_case("from") => Some(0.0),
            CssToken::Ident(k) if k.eq_ignore_ascii_case("to") => Some(100.0),
            CssToken::Percentage(p) => Some(*p),
            _ => None,
        };
        if let Some(pct) = stop_pct {
            while i < tokens.len() && !matches!(tokens[i], CssToken::LeftBrace) {
                i += 1;
            }
            if i < tokens.len() {
                i += 1;
                let mut depth = 1usize;
                let start = i;
                while i < tokens.len() && depth > 0 {
                    match tokens[i] {
                        CssToken::LeftBrace => depth += 1,
                        CssToken::RightBrace => depth -= 1,
                        _ => {}
                    }
                    if depth > 0 {
                        i += 1;
                    }
                }
                let mut css_str = String::new();
                for t in &tokens[start..i] {
                    css_str.push_str(&t.to_string());
                }
                let decls = crate::css::parse_inline_style(&css_str);
                stops.push((pct, decls));
            }
        }
        i += 1;
    }
    KeyframesRule {
        name: name.to_string(),
        stops,
    }
}

fn parse_font_face(decls: &[Declaration]) -> FontFaceRule {
    let mut ff = FontFaceRule::default();
    for d in decls {
        match d.property.as_str() {
            "font-family" => {
                if let CssValue::String(s) | CssValue::Keyword(s) = &d.value {
                    ff.family = s.clone();
                }
            }
            "src" => match &d.value {
                CssValue::Url(u) => ff.src = u.clone(),
                CssValue::List(items) => {
                    if let Some(CssValue::Url(u)) =
                        items.iter().find(|v| matches!(v, CssValue::Url(_)))
                    {
                        ff.src = u.clone();
                    }
                }
                _ => {}
            },
            "font-weight" => match &d.value {
                CssValue::Keyword(k) if k == "bold" => ff.weight = FontWeight::BOLD,
                CssValue::Number(n) => ff.weight = FontWeight(*n as u16),
                _ => {}
            },
            "font-style" => {
                if let CssValue::Keyword(k) = &d.value
                    && k == "italic"
                {
                    ff.style = FontStyle::Italic;
                }
            }
            _ => {}
        }
    }
    ff
}

fn media_matches(prelude: &[CssToken], ctx: &StyleContext) -> bool {
    let viewport = ctx.viewport;
    let mut negated = false;
    if let Some(CssToken::Ident(first)) = prelude.first()
        && first.eq_ignore_ascii_case("not")
    {
        negated = true;
    }

    let mut matched = true;
    let mut i = 0;
    while i < prelude.len() {
        if let CssToken::Ident(feat) = &prelude[i] {
            let lower = feat.to_ascii_lowercase();
            match lower.as_str() {
                "print" => {
                    matched = false;
                    break;
                }
                "min-width" | "max-width" | "min-height" | "max-height" => {
                    let mut j = i + 1;
                    while j < prelude.len() {
                        if let CssToken::Dimension { value, unit, .. } = &prelude[j]
                            && let Some(u) = LengthUnit::parse(unit)
                        {
                            let px = unit_to_px(*value, u, 16.0, 16.0, viewport);
                            if (lower == "min-width" && viewport.width < px)
                                || (lower == "max-width" && viewport.width > px)
                                || (lower == "min-height" && viewport.height < px)
                                || (lower == "max-height" && viewport.height > px)
                            {
                                matched = false;
                            }
                            break;
                        }
                        j += 1;
                    }
                }
                "prefers-color-scheme" => {
                    let mut j = i + 1;
                    while j < prelude.len() {
                        if let CssToken::Ident(scheme) = &prelude[j] {
                            let is_dark = scheme.eq_ignore_ascii_case("dark");
                            let is_light = scheme.eq_ignore_ascii_case("light");
                            if (is_dark && !ctx.dark_mode) || (is_light && ctx.dark_mode) {
                                matched = false;
                            }
                            break;
                        }
                        j += 1;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }

    if negated { !matched } else { matched }
}

#[derive(Clone, Copy)]
struct CascadeEntry<'a> {
    decl: &'a Declaration,
    rank: u8,
    specificity: Specificity,
    order: usize,
}

#[allow(clippy::too_many_arguments)]
fn compute_node_recursive(
    doc: &Document,
    node_id: NodeId,
    parent_style: &ComputedStyle,
    root_font_size: f64,
    ua_rules: &[IndexedRule<'_>],
    author_rules: &[IndexedRule<'_>],
    inline_styles: &[(NodeId, Vec<Declaration>)],
    ctx: &StyleContext,
    tree: &mut StyledTree,
) {
    let viewport = ctx.viewport;
    let node = doc.get(node_id);
    let (computed, next_root_font_size) = match &node.data {
        NodeData::Element { .. } => {
            let mut entries: Vec<CascadeEntry<'_>> = Vec::new();

            for r in ua_rules {
                if let Some(spec) = r.rule.selectors.max_matching_specificity_with_state(
                    doc,
                    node_id,
                    None,
                    &ctx.interaction,
                ) {
                    for decl in &r.rule.declarations {
                        entries.push(CascadeEntry {
                            decl,
                            rank: if decl.important { 5 } else { 0 },
                            specificity: spec,
                            order: r.order,
                        });
                    }
                }
            }

            for r in author_rules {
                if let Some(spec) = r.rule.selectors.max_matching_specificity_with_state(
                    doc,
                    node_id,
                    None,
                    &ctx.interaction,
                ) {
                    for decl in &r.rule.declarations {
                        entries.push(CascadeEntry {
                            decl,
                            rank: if decl.important { 3 } else { 1 },
                            specificity: spec,
                            order: r.order,
                        });
                    }
                }
            }

            if let Some((_, decls)) = inline_styles.iter().find(|(id, _)| *id == node_id) {
                for (idx, decl) in decls.iter().enumerate() {
                    entries.push(CascadeEntry {
                        decl,
                        rank: if decl.important { 4 } else { 2 },
                        specificity: Specificity(0, 0, 0),
                        order: idx,
                    });
                }
            }

            entries.sort_by(|a, b| {
                a.rank
                    .cmp(&b.rank)
                    .then_with(|| a.specificity.cmp(&b.specificity))
                    .then_with(|| a.order.cmp(&b.order))
            });

            let mut style = ComputedStyle::inherit_from(parent_style);
            let is_root = node
                .parent
                .is_some_and(|p| matches!(doc.get(p).data, NodeData::Document));

            // Passe 0 : propriétés personnalisées `--*` (pour `var(--x)`).
            for entry in &entries {
                if entry.decl.property.starts_with("--") {
                    let resolved =
                        resolve_var_tokens(&entry.decl.raw_tokens, &style.custom_properties, 0);
                    style
                        .custom_properties
                        .insert(entry.decl.property.clone(), resolved);
                }
            }

            // Passe 1 : `font-size` d'abord pour que `em` sur les autres propriétés utilise la bonne taille.
            for entry in &entries {
                if entry.decl.property == "font-size" {
                    let val = resolve_declaration_value(entry.decl, &style.custom_properties);
                    apply_font_size(&val, parent_style, root_font_size, viewport, &mut style);
                }
            }

            let effective_root_fs = if is_root {
                style.font_size
            } else {
                root_font_size
            };

            // Passe 2 : toutes les autres propriétés.
            for entry in &entries {
                if entry.decl.property != "font-size" && !entry.decl.property.starts_with("--") {
                    let resolved_val =
                        resolve_declaration_value(entry.decl, &style.custom_properties);
                    apply_declaration_with_value(
                        &entry.decl.property,
                        &resolved_val,
                        &entry.decl.raw_tokens,
                        parent_style,
                        effective_root_fs,
                        viewport,
                        &mut style,
                    );
                }
            }

            // Pseudo-éléments `::before` et `::after`
            for pseudo in [PseudoElement::Before, PseudoElement::After] {
                if let Some(p_style) = compute_pseudo_style(
                    doc,
                    node_id,
                    pseudo,
                    &style,
                    effective_root_fs,
                    author_rules,
                    ctx,
                ) {
                    tree.set_pseudo_style(node_id, pseudo, p_style);
                }
            }

            (style, effective_root_fs)
        }
        _ => (ComputedStyle::inherit_from(parent_style), root_font_size),
    };

    for child in doc.children(node_id) {
        compute_node_recursive(
            doc,
            child,
            &computed,
            next_root_font_size,
            ua_rules,
            author_rules,
            inline_styles,
            ctx,
            tree,
        );
    }

    tree.set_style(node_id, computed);
}

fn apply_font_size(
    value: &CssValue,
    parent: &ComputedStyle,
    root_fs: f64,
    viewport: Viewport,
    style: &mut ComputedStyle,
) {
    match value {
        CssValue::Keyword(k) => match k.as_str() {
            "inherit" | "unset" => style.font_size = parent.font_size,
            "initial" | "medium" => style.font_size = 16.0,
            "xx-small" => style.font_size = 9.0,
            "x-small" => style.font_size = 10.0,
            "small" => style.font_size = 13.0,
            "large" => style.font_size = 18.0,
            "x-large" => style.font_size = 24.0,
            "xx-large" => style.font_size = 32.0,
            "smaller" => style.font_size = parent.font_size / 1.2,
            "larger" => style.font_size = parent.font_size * 1.2,
            _ => {}
        },
        CssValue::Length(v, unit) => {
            style.font_size = unit_to_px(*v, *unit, parent.font_size, root_fs, viewport).max(0.0);
        }
        CssValue::Percentage(p) => {
            style.font_size = (parent.font_size * (*p / 100.0)).max(0.0);
        }
        CssValue::Number(v) if *v == 0.0 => style.font_size = 0.0,
        _ => {}
    }
}

fn resolve_declaration_value(
    decl: &Declaration,
    custom_props: &HashMap<String, Vec<CssToken>>,
) -> CssValue {
    let has_var = decl
        .raw_tokens
        .iter()
        .any(|t| matches!(t, CssToken::Function(name) if name.eq_ignore_ascii_case("var")));
    if !has_var {
        return decl.value.clone();
    }
    let expanded = resolve_var_tokens(&decl.raw_tokens, custom_props, 0);
    parse_value_tokens(&expanded)
}

fn resolve_var_tokens(
    tokens: &[CssToken],
    custom_props: &HashMap<String, Vec<CssToken>>,
    depth: usize,
) -> Vec<CssToken> {
    if depth >= 16 {
        return tokens.to_vec();
    }
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        if let CssToken::Function(name) = &tokens[i]
            && name.eq_ignore_ascii_case("var")
        {
            let mut paren_depth = 1usize;
            let start = i + 1;
            let mut end = start;
            while end < tokens.len() {
                match &tokens[end] {
                    CssToken::Function(_) | CssToken::LeftParen => paren_depth += 1,
                    CssToken::RightParen => {
                        paren_depth -= 1;
                        if paren_depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                end += 1;
            }
            let inner = &tokens[start..end];
            let comma_pos = inner.iter().position(|t| matches!(t, CssToken::Comma));
            let name_tokens = comma_pos.map_or(inner, |p| &inner[..p]);
            let fallback_tokens = comma_pos.map(|p| &inner[p + 1..]);

            let var_name = name_tokens.iter().find_map(|t| match t {
                CssToken::Ident(s) if s.starts_with("--") => Some(s.as_str()),
                _ => None,
            });
            if let Some(vn) = var_name {
                if let Some(val_toks) = custom_props.get(vn) {
                    out.extend(resolve_var_tokens(val_toks, custom_props, depth + 1));
                } else if let Some(fb) = fallback_tokens {
                    out.extend(resolve_var_tokens(fb, custom_props, depth + 1));
                }
            }
            i = if end < tokens.len() { end + 1 } else { end };
            continue;
        }
        out.push(tokens[i].clone());
        i += 1;
    }
    out
}

fn compute_pseudo_style(
    doc: &Document,
    node_id: NodeId,
    pseudo: PseudoElement,
    element_style: &ComputedStyle,
    root_fs: f64,
    author_rules: &[IndexedRule<'_>],
    ctx: &StyleContext,
) -> Option<ComputedStyle> {
    let viewport = ctx.viewport;
    let mut entries: Vec<CascadeEntry<'_>> = Vec::new();
    for r in author_rules {
        if let Some(spec) = r.rule.selectors.max_matching_specificity_with_state(
            doc,
            node_id,
            Some(pseudo),
            &ctx.interaction,
        ) {
            for decl in &r.rule.declarations {
                entries.push(CascadeEntry {
                    decl,
                    rank: if decl.important { 3 } else { 1 },
                    specificity: spec,
                    order: r.order,
                });
            }
        }
    }
    if entries.is_empty() {
        return None;
    }
    entries.sort_by(|a, b| {
        a.rank
            .cmp(&b.rank)
            .then_with(|| a.specificity.cmp(&b.specificity))
            .then_with(|| a.order.cmp(&b.order))
    });
    let mut style = ComputedStyle::inherit_from(element_style);
    for entry in &entries {
        if entry.decl.property == "font-size" {
            let val = resolve_declaration_value(entry.decl, &style.custom_properties);
            apply_font_size(&val, element_style, root_fs, viewport, &mut style);
        }
    }
    for entry in &entries {
        if entry.decl.property != "font-size" && !entry.decl.property.starts_with("--") {
            let val = resolve_declaration_value(entry.decl, &style.custom_properties);
            apply_declaration_with_value(
                &entry.decl.property,
                &val,
                &entry.decl.raw_tokens,
                element_style,
                root_fs,
                viewport,
                &mut style,
            );
        }
    }
    style.content.as_ref()?;
    Some(style)
}

fn apply_declaration_with_value(
    prop: &str,
    val: &CssValue,
    raw_tokens: &[CssToken],
    parent: &ComputedStyle,
    root_fs: f64,
    viewport: Viewport,
    style: &mut ComputedStyle,
) {
    if let CssValue::Keyword(kw) = val {
        match kw.as_str() {
            "inherit" => {
                copy_property(prop, parent, style);
                return;
            }
            "initial" => {
                copy_property(prop, &ComputedStyle::initial(), style);
                return;
            }
            "unset" => {
                if is_inheritable(prop) {
                    copy_property(prop, parent, style);
                } else {
                    copy_property(prop, &ComputedStyle::initial(), style);
                }
                return;
            }
            _ => {}
        }
    }

    let em = style.font_size;
    match prop {
        "display" => {
            if let CssValue::Keyword(k) = val {
                style.display = match k.as_str() {
                    "block" => Display::Block,
                    "inline" => Display::Inline,
                    "inline-block" => Display::InlineBlock,
                    "flex" => Display::Flex,
                    "grid" => Display::Grid,
                    "none" => Display::None,
                    _ => style.display,
                };
            }
        }
        "box-sizing" => {
            if let CssValue::Keyword(k) = val {
                style.box_sizing = match k.as_str() {
                    "border-box" => BoxSizing::BorderBox,
                    "content-box" => BoxSizing::ContentBox,
                    _ => style.box_sizing,
                };
            }
        }
        "visibility" => {
            if let CssValue::Keyword(k) = val {
                style.visibility = match k.as_str() {
                    "visible" => Visibility::Visible,
                    "hidden" => Visibility::Hidden,
                    "collapse" => Visibility::Collapse,
                    _ => style.visibility,
                };
            }
        }
        "overflow" => {
            if let CssValue::Keyword(k) = val {
                style.overflow = match k.as_str() {
                    "visible" => Overflow::Visible,
                    "hidden" => Overflow::Hidden,
                    "scroll" => Overflow::Scroll,
                    "auto" => Overflow::Auto,
                    _ => style.overflow,
                };
            }
        }
        "opacity" => {
            if let CssValue::Number(n) = val {
                style.opacity = n.clamp(0.0, 1.0);
            }
        }
        "top" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.top = d;
            }
        }
        "right" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.right = d;
            }
        }
        "bottom" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.bottom = d;
            }
        }
        "left" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.left = d;
            }
        }
        "border-radius" => {
            let mut edges = EdgeSizes::ZERO;
            apply_edges_shorthand(val, em, root_fs, viewport, &mut edges);
            style.border_radius = [
                edges.top.max(0.0),
                edges.right.max(0.0),
                edges.bottom.max(0.0),
                edges.left.max(0.0),
            ];
        }
        "text-decoration" => {
            if let CssValue::Keyword(k) = val {
                style.text_decoration = match k.as_str() {
                    "none" => TextDecoration::None,
                    "underline" => TextDecoration::Underline,
                    "line-through" => TextDecoration::LineThrough,
                    _ => style.text_decoration,
                };
            }
        }
        "font-family" => match val {
            CssValue::Keyword(k) | CssValue::String(k) => style.font_family = k.clone(),
            CssValue::List(items) => {
                if let Some(CssValue::Keyword(k) | CssValue::String(k)) = items.first() {
                    style.font_family = k.clone();
                }
            }
            _ => {}
        },
        "content" => {
            if let CssValue::String(s) = val {
                style.content = Some(s.clone());
            } else if let CssValue::Keyword(k) = val
                && k == "none"
            {
                style.content = None;
            }
        }
        "position" => {
            if let CssValue::Keyword(k) = val {
                style.position = match k.as_str() {
                    "static" => Position::Static,
                    "relative" => Position::Relative,
                    "absolute" => Position::Absolute,
                    "fixed" => Position::Fixed,
                    _ => style.position,
                };
            }
        }
        "z-index" => match val {
            CssValue::Keyword(k) if k == "auto" => style.z_index = None,
            CssValue::Number(n) => style.z_index = Some(*n as i32),
            _ => {}
        },
        "width" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.width = d;
            }
        }
        "height" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.height = d;
            }
        }
        "min-width" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.min_width = d;
            }
        }
        "max-width" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.max_width = d;
            }
        }
        "min-height" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.min_height = d;
            }
        }
        "max-height" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.max_height = d;
            }
        }
        "margin" => apply_edges_shorthand(val, em, root_fs, viewport, &mut style.margin),
        "margin-top" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.margin.top = px;
            }
        }
        "margin-right" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.margin.right = px;
            }
        }
        "margin-bottom" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.margin.bottom = px;
            }
        }
        "margin-left" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.margin.left = px;
            }
        }
        "padding" => apply_edges_shorthand(val, em, root_fs, viewport, &mut style.padding),
        "padding-top" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.padding.top = px.max(0.0);
            }
        }
        "padding-right" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.padding.right = px.max(0.0);
            }
        }
        "padding-bottom" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.padding.bottom = px.max(0.0);
            }
        }
        "padding-left" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.padding.left = px.max(0.0);
            }
        }
        "border" => {
            let side = parse_border_side(val, em, root_fs, viewport, style.color);
            style.border.top = side;
            style.border.right = side;
            style.border.bottom = side;
            style.border.left = side;
        }
        "border-top" => {
            style.border.top = parse_border_side(val, em, root_fs, viewport, style.color);
        }
        "border-right" => {
            style.border.right = parse_border_side(val, em, root_fs, viewport, style.color);
        }
        "border-bottom" => {
            style.border.bottom = parse_border_side(val, em, root_fs, viewport, style.color);
        }
        "border-left" => {
            style.border.left = parse_border_side(val, em, root_fs, viewport, style.color);
        }
        "border-width" => {
            let mut edges = EdgeSizes::ZERO;
            apply_edges_shorthand(val, em, root_fs, viewport, &mut edges);
            style.border.top.width = edges.top.max(0.0);
            style.border.right.width = edges.right.max(0.0);
            style.border.bottom.width = edges.bottom.max(0.0);
            style.border.left.width = edges.left.max(0.0);
        }
        "border-style" => {
            if let Some(bs) = parse_border_style(val) {
                style.border.top.style = bs;
                style.border.right.style = bs;
                style.border.bottom.style = bs;
                style.border.left.style = bs;
            }
        }
        "border-color" => {
            if let CssValue::Color(c) = val {
                style.border.top.color = *c;
                style.border.right.color = *c;
                style.border.bottom.color = *c;
                style.border.left.color = *c;
            }
        }
        "color" => {
            if let CssValue::Color(c) = val {
                style.color = *c;
            }
        }
        "background-color" => {
            if let CssValue::Color(c) = val {
                style.background_color = *c;
            }
        }
        "background" => match val {
            CssValue::Color(c) => style.background_color = *c,
            CssValue::List(items) => {
                if let Some(CssValue::Color(c)) =
                    items.iter().find(|v| matches!(v, CssValue::Color(_)))
                {
                    style.background_color = *c;
                }
            }
            _ => {}
        },
        "font-weight" => match val {
            CssValue::Keyword(k) => match k.as_str() {
                "normal" => style.font_weight = FontWeight::NORMAL,
                "bold" => style.font_weight = FontWeight::BOLD,
                "bolder" => {
                    style.font_weight = FontWeight((parent.font_weight.0 + 300).min(900));
                }
                "lighter" => {
                    style.font_weight =
                        FontWeight(parent.font_weight.0.saturating_sub(300).max(100));
                }
                _ => {}
            },
            CssValue::Number(n) => {
                style.font_weight = FontWeight((*n).clamp(1.0, 1000.0) as u16);
            }
            _ => {}
        },
        "font-style" => {
            if let CssValue::Keyword(k) = val {
                style.font_style = match k.as_str() {
                    "italic" | "oblique" => FontStyle::Italic,
                    "normal" => FontStyle::Normal,
                    _ => style.font_style,
                };
            }
        }
        "line-height" => match val {
            CssValue::Keyword(k) if k == "normal" => style.line_height = em * 1.2,
            CssValue::Number(n) => style.line_height = (em * *n).max(0.0),
            CssValue::Percentage(p) => style.line_height = (em * (*p / 100.0)).max(0.0),
            CssValue::Length(v, u) => {
                style.line_height = unit_to_px(*v, *u, em, root_fs, viewport).max(0.0);
            }
            _ => {}
        },
        "text-align" => {
            if let CssValue::Keyword(k) = val {
                style.text_align = match k.as_str() {
                    "left" | "start" => TextAlign::Left,
                    "right" | "end" => TextAlign::Right,
                    "center" => TextAlign::Center,
                    "justify" => TextAlign::Justify,
                    _ => style.text_align,
                };
            }
        }
        "flex-direction" => {
            if let CssValue::Keyword(k) = val {
                style.flex_direction = match k.as_str() {
                    "row" => FlexDirection::Row,
                    "row-reverse" => FlexDirection::RowReverse,
                    "column" => FlexDirection::Column,
                    "column-reverse" => FlexDirection::ColumnReverse,
                    _ => style.flex_direction,
                };
            }
        }
        "justify-content" => {
            if let CssValue::Keyword(k) = val {
                style.justify_content = match k.as_str() {
                    "flex-start" | "start" => JustifyContent::FlexStart,
                    "flex-end" | "end" => JustifyContent::FlexEnd,
                    "center" => JustifyContent::Center,
                    "space-between" => JustifyContent::SpaceBetween,
                    "space-around" => JustifyContent::SpaceAround,
                    "space-evenly" => JustifyContent::SpaceEvenly,
                    _ => style.justify_content,
                };
            }
        }
        "align-items" => {
            if let CssValue::Keyword(k) = val {
                style.align_items = match k.as_str() {
                    "stretch" => AlignItems::Stretch,
                    "flex-start" | "start" => AlignItems::FlexStart,
                    "flex-end" | "end" => AlignItems::FlexEnd,
                    "center" => AlignItems::Center,
                    "baseline" => AlignItems::Baseline,
                    _ => style.align_items,
                };
            }
        }
        "flex-wrap" => {
            if let CssValue::Keyword(k) = val {
                style.flex_wrap = match k.as_str() {
                    "nowrap" => FlexWrap::Nowrap,
                    "wrap" => FlexWrap::Wrap,
                    "wrap-reverse" => FlexWrap::WrapReverse,
                    _ => style.flex_wrap,
                };
            }
        }
        "gap" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                let g = px.max(0.0);
                style.gap = g;
                style.row_gap = g;
                style.column_gap = g;
            }
        }
        "row-gap" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.row_gap = px.max(0.0);
            }
        }
        "column-gap" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.column_gap = px.max(0.0);
            }
        }
        "flex-grow" => {
            if let CssValue::Number(n) = val {
                style.flex_grow = n.max(0.0);
            }
        }
        "flex-shrink" => {
            if let CssValue::Number(n) = val {
                style.flex_shrink = n.max(0.0);
            }
        }
        "flex-basis" => {
            if let Some(d) = parse_dimension(val, em, root_fs, viewport) {
                style.flex_basis = d;
            }
        }
        "flex" => match val {
            CssValue::Number(n) => {
                style.flex_grow = n.max(0.0);
                style.flex_shrink = 1.0;
                style.flex_basis = Dimension::Px(0.0);
            }
            CssValue::Keyword(k) if k == "none" => {
                style.flex_grow = 0.0;
                style.flex_shrink = 0.0;
                style.flex_basis = Dimension::Auto;
            }
            CssValue::List(items) => {
                if let Some(CssValue::Number(g)) = items.first() {
                    style.flex_grow = g.max(0.0);
                }
                if let Some(CssValue::Number(s)) = items.get(1) {
                    style.flex_shrink = s.max(0.0);
                }
                if let Some(b) = items.get(2)
                    && let Some(d) = parse_dimension(b, em, root_fs, viewport)
                {
                    style.flex_basis = d;
                }
            }
            _ => {}
        },
        "grid-template-columns" => {
            style.grid_template_columns = parse_grid_tracks(raw_tokens, em, root_fs, viewport);
        }
        "grid-template-rows" => {
            style.grid_template_rows = parse_grid_tracks(raw_tokens, em, root_fs, viewport);
        }
        "grid-column" => {
            style.grid_column = parse_grid_placement(raw_tokens);
        }
        "grid-row" => {
            style.grid_row = parse_grid_placement(raw_tokens);
        }
        "background-image" => {
            if let Some(bg) = parse_background_image(val, raw_tokens) {
                style.background_image = bg;
            }
        }
        "box-shadow" => {
            style.box_shadow = parse_box_shadows(raw_tokens, em, root_fs, viewport, style.color);
        }
        "transform" => {
            style.transform = parse_transforms(raw_tokens, em, root_fs, viewport);
        }
        "transition" => {
            style.transition = parse_transitions(raw_tokens);
        }
        "animation" => {
            style.animation = parse_animations(raw_tokens);
        }
        "white-space" => {
            if let CssValue::Keyword(k) = val {
                style.white_space = match k.as_str() {
                    "normal" => WhiteSpace::Normal,
                    "nowrap" => WhiteSpace::Nowrap,
                    "pre" => WhiteSpace::Pre,
                    "pre-wrap" => WhiteSpace::PreWrap,
                    "pre-line" => WhiteSpace::PreLine,
                    _ => style.white_space,
                };
            }
        }
        "text-transform" => {
            if let CssValue::Keyword(k) = val {
                style.text_transform = match k.as_str() {
                    "none" => TextTransform::None,
                    "uppercase" => TextTransform::Uppercase,
                    "lowercase" => TextTransform::Lowercase,
                    "capitalize" => TextTransform::Capitalize,
                    _ => style.text_transform,
                };
            }
        }
        "letter-spacing" => {
            if let Some(px) = parse_px(val, em, root_fs, viewport) {
                style.letter_spacing = px;
            }
        }
        "cursor" => {
            if let CssValue::Keyword(k) = val {
                style.cursor = match k.as_str() {
                    "auto" => Cursor::Auto,
                    "default" => Cursor::Default,
                    "pointer" => Cursor::Pointer,
                    "text" => Cursor::Text,
                    "move" => Cursor::Move,
                    "not-allowed" => Cursor::NotAllowed,
                    _ => style.cursor,
                };
            }
        }
        "pointer-events" => {
            if let CssValue::Keyword(k) = val {
                style.pointer_events = k != "none";
            }
        }
        _ => {}
    }
}

fn is_inheritable(prop: &str) -> bool {
    matches!(
        prop,
        "color" | "font-size" | "font-weight" | "font-style" | "line-height" | "text-align"
    )
}

fn copy_property(prop: &str, src: &ComputedStyle, dst: &mut ComputedStyle) {
    match prop {
        "display" => dst.display = src.display,
        "position" => dst.position = src.position,
        "z-index" => dst.z_index = src.z_index,
        "width" => dst.width = src.width,
        "height" => dst.height = src.height,
        "min-width" => dst.min_width = src.min_width,
        "max-width" => dst.max_width = src.max_width,
        "min-height" => dst.min_height = src.min_height,
        "max-height" => dst.max_height = src.max_height,
        "margin" => dst.margin = src.margin,
        "margin-top" => dst.margin.top = src.margin.top,
        "margin-right" => dst.margin.right = src.margin.right,
        "margin-bottom" => dst.margin.bottom = src.margin.bottom,
        "margin-left" => dst.margin.left = src.margin.left,
        "padding" => dst.padding = src.padding,
        "padding-top" => dst.padding.top = src.padding.top,
        "padding-right" => dst.padding.right = src.padding.right,
        "padding-bottom" => dst.padding.bottom = src.padding.bottom,
        "padding-left" => dst.padding.left = src.padding.left,
        "border" => dst.border = src.border,
        "color" => dst.color = src.color,
        "background-color" | "background" => dst.background_color = src.background_color,
        "font-size" => dst.font_size = src.font_size,
        "font-weight" => dst.font_weight = src.font_weight,
        "font-style" => dst.font_style = src.font_style,
        "line-height" => dst.line_height = src.line_height,
        "text-align" => dst.text_align = src.text_align,
        "flex-direction" => dst.flex_direction = src.flex_direction,
        "justify-content" => dst.justify_content = src.justify_content,
        "align-items" => dst.align_items = src.align_items,
        "flex-wrap" => dst.flex_wrap = src.flex_wrap,
        "gap" => dst.gap = src.gap,
        _ => {}
    }
}

fn unit_to_px(value: f64, unit: LengthUnit, em: f64, root_fs: f64, viewport: Viewport) -> f64 {
    match unit {
        LengthUnit::Px => value,
        LengthUnit::Em => value * em,
        LengthUnit::Rem => value * root_fs,
        LengthUnit::Vw => value * (viewport.width / 100.0),
        LengthUnit::Vh => value * (viewport.height / 100.0),
        LengthUnit::Vmin => value * (viewport.width.min(viewport.height) / 100.0),
        LengthUnit::Vmax => value * (viewport.width.max(viewport.height) / 100.0),
        LengthUnit::Pt => value * (96.0 / 72.0),
        LengthUnit::In => value * 96.0,
        LengthUnit::Cm => value * (96.0 / 2.54),
        LengthUnit::Mm => value * (96.0 / 25.4),
    }
}

fn parse_px(val: &CssValue, em: f64, root_fs: f64, viewport: Viewport) -> Option<f64> {
    match val {
        CssValue::Length(v, unit) => Some(unit_to_px(*v, *unit, em, root_fs, viewport)),
        CssValue::Number(v) if *v == 0.0 => Some(0.0),
        CssValue::Function { name, args }
            if matches!(name.as_str(), "calc" | "min" | "max" | "clamp") =>
        {
            match eval_math_function(name, args, em, root_fs, viewport)? {
                Dimension::Px(px) => Some(px),
                Dimension::Calc { px, percent: 0.0 } => Some(px),
                _ => None,
            }
        }
        _ => None,
    }
}

fn parse_dimension(val: &CssValue, em: f64, root_fs: f64, viewport: Viewport) -> Option<Dimension> {
    match val {
        CssValue::Keyword(k) if k == "auto" => Some(Dimension::Auto),
        CssValue::Percentage(p) => Some(Dimension::Percent(*p)),
        CssValue::Function { name, args }
            if matches!(name.as_str(), "calc" | "min" | "max" | "clamp") =>
        {
            eval_math_function(name, args, em, root_fs, viewport)
        }
        _ => parse_px(val, em, root_fs, viewport).map(Dimension::Px),
    }
}

#[derive(Clone, Copy)]
struct CalcVal {
    px: f64,
    percent: f64,
}

fn eval_math_function(
    name: &str,
    args: &[CssValue],
    em: f64,
    root_fs: f64,
    viewport: Viewport,
) -> Option<Dimension> {
    let to_dim = |cv: CalcVal| -> Dimension {
        if cv.percent.abs() < 1e-9 {
            Dimension::Px(cv.px)
        } else if cv.px.abs() < 1e-9 {
            Dimension::Percent(cv.percent)
        } else {
            Dimension::Calc {
                px: cv.px,
                percent: cv.percent,
            }
        }
    };

    match name {
        "calc" => {
            let cv = eval_calc_expr(args, em, root_fs, viewport)?;
            Some(to_dim(cv))
        }
        "min" | "max" => {
            let mut best: Option<f64> = None;
            for arg in args {
                let px = match arg {
                    CssValue::Length(v, u) => unit_to_px(*v, *u, em, root_fs, viewport),
                    CssValue::Number(v) => *v,
                    CssValue::Function { name: n, args: a } => {
                        match eval_math_function(n, a, em, root_fs, viewport)? {
                            Dimension::Px(p) => p,
                            _ => return None,
                        }
                    }
                    _ => return None,
                };
                best = Some(match best {
                    None => px,
                    Some(b) => {
                        if name == "min" {
                            b.min(px)
                        } else {
                            b.max(px)
                        }
                    }
                });
            }
            best.map(Dimension::Px)
        }
        "clamp" if args.len() == 3 => {
            let lo = parse_px(&args[0], em, root_fs, viewport)?;
            let v = parse_px(&args[1], em, root_fs, viewport)?;
            let hi = parse_px(&args[2], em, root_fs, viewport)?;
            Some(Dimension::Px(v.max(lo).min(hi)))
        }
        _ => None,
    }
}

fn eval_calc_expr(
    items: &[CssValue],
    em: f64,
    root_fs: f64,
    viewport: Viewport,
) -> Option<CalcVal> {
    let val_of = |v: &CssValue| -> Option<(CalcVal, Option<f64>)> {
        match v {
            CssValue::Length(n, u) => Some((
                CalcVal {
                    px: unit_to_px(*n, *u, em, root_fs, viewport),
                    percent: 0.0,
                },
                None,
            )),
            CssValue::Percentage(p) => Some((
                CalcVal {
                    px: 0.0,
                    percent: *p,
                },
                None,
            )),
            CssValue::Number(n) => Some((
                CalcVal {
                    px: *n,
                    percent: 0.0,
                },
                Some(*n),
            )),
            _ => None,
        }
    };

    if items.is_empty() {
        return None;
    }
    let (mut acc, _) = val_of(&items[0])?;
    let mut i = 1;
    while i + 1 < items.len() {
        let op = match &items[i] {
            CssValue::Raw(toks) => match toks.first() {
                Some(CssToken::Delim(c)) => *c,
                _ => return None,
            },
            _ => return None,
        };
        let (rhs, scalar) = val_of(&items[i + 1])?;
        match op {
            '+' => {
                acc.px += rhs.px;
                acc.percent += rhs.percent;
            }
            '-' => {
                acc.px -= rhs.px;
                acc.percent -= rhs.percent;
            }
            '*' => {
                let s = scalar?;
                acc.px *= s;
                acc.percent *= s;
            }
            '/' => {
                let s = scalar?;
                if s == 0.0 {
                    return None;
                }
                acc.px /= s;
                acc.percent /= s;
            }
            _ => return None,
        }
        i += 2;
    }
    Some(acc)
}

fn parse_grid_tracks(
    tokens: &[CssToken],
    em: f64,
    root_fs: f64,
    viewport: Viewport,
) -> Vec<GridTrack> {
    let mut tracks = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            CssToken::Whitespace => {}
            CssToken::Ident(k) if k.eq_ignore_ascii_case("auto") => tracks.push(GridTrack::Auto),
            CssToken::Percentage(p) => tracks.push(GridTrack::Percent(*p)),
            CssToken::Dimension { value, unit, .. } => {
                if unit.eq_ignore_ascii_case("fr") {
                    tracks.push(GridTrack::Fr(*value));
                } else if let Some(u) = LengthUnit::parse(unit) {
                    tracks.push(GridTrack::Px(unit_to_px(*value, u, em, root_fs, viewport)));
                }
            }
            CssToken::Function(name) if name.eq_ignore_ascii_case("repeat") => {
                let mut depth = 1usize;
                let start = i + 1;
                let mut end = start;
                while end < tokens.len() {
                    match &tokens[end] {
                        CssToken::Function(_) | CssToken::LeftParen => depth += 1,
                        CssToken::RightParen => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    end += 1;
                }
                let inner = &tokens[start..end];
                if let Some(comma) = inner.iter().position(|t| matches!(t, CssToken::Comma)) {
                    let count = inner[..comma]
                        .iter()
                        .find_map(|t| match t {
                            CssToken::Number { value, .. } => Some((*value as usize).min(64)),
                            _ => None,
                        })
                        .unwrap_or(1);
                    let pattern = parse_grid_tracks(&inner[comma + 1..], em, root_fs, viewport);
                    for _ in 0..count {
                        tracks.extend(pattern.iter().copied());
                    }
                }
                i = end;
            }
            CssToken::Function(name) if name.eq_ignore_ascii_case("minmax") => {
                let mut depth = 1usize;
                let start = i + 1;
                let mut end = start;
                while end < tokens.len() {
                    match &tokens[end] {
                        CssToken::Function(_) | CssToken::LeftParen => depth += 1,
                        CssToken::RightParen => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    end += 1;
                }
                let inner = &tokens[start..end];
                if let Some(comma) = inner.iter().position(|t| matches!(t, CssToken::Comma)) {
                    let lo = parse_grid_tracks(&inner[..comma], em, root_fs, viewport)
                        .into_iter()
                        .next()
                        .and_then(|t| match t {
                            GridTrack::Px(p) => Some(p),
                            _ => None,
                        })
                        .unwrap_or(0.0);
                    let hi = parse_grid_tracks(&inner[comma + 1..], em, root_fs, viewport)
                        .into_iter()
                        .next()
                        .and_then(|t| match t {
                            GridTrack::Px(p) => Some(p),
                            _ => None,
                        })
                        .unwrap_or(f64::INFINITY);
                    tracks.push(GridTrack::MinMax(lo, hi));
                }
                i = end;
            }
            _ => {}
        }
        i += 1;
    }
    tracks
}

fn parse_grid_placement(tokens: &[CssToken]) -> GridPlacement {
    let nums: Vec<i32> = tokens
        .iter()
        .filter_map(|t| match t {
            CssToken::Number { value, .. } => Some(*value as i32),
            _ => None,
        })
        .collect();
    match nums.as_slice() {
        [s] => GridPlacement {
            start: Some(*s),
            end: None,
        },
        [s, e, ..] => GridPlacement {
            start: Some(*s),
            end: Some(*e),
        },
        [] => GridPlacement::default(),
    }
}

fn parse_background_image(val: &CssValue, raw_tokens: &[CssToken]) -> Option<BackgroundImage> {
    if let CssValue::Url(u) = val {
        return Some(BackgroundImage::Url(u.clone()));
    }
    if let CssValue::Function { name, args } = val
        && name == "linear-gradient"
    {
        let mut angle_deg = 180.0;
        let mut stops = Vec::new();
        for arg in args {
            match arg {
                CssValue::Color(c) => stops.push((*c, None)),
                CssValue::Percentage(p) => {
                    if let Some(last) = stops.last_mut() {
                        last.1 = Some(*p);
                    }
                }
                _ => {}
            }
        }
        for tok in raw_tokens {
            if let CssToken::Dimension { value, unit, .. } = tok
                && unit.eq_ignore_ascii_case("deg")
            {
                angle_deg = *value;
                break;
            }
        }
        if !stops.is_empty() {
            return Some(BackgroundImage::LinearGradient { angle_deg, stops });
        }
    }
    None
}

fn parse_box_shadows(
    tokens: &[CssToken],
    em: f64,
    root_fs: f64,
    viewport: Viewport,
    current_color: Color,
) -> Vec<BoxShadow> {
    let mut shadows = Vec::new();
    for group in tokens.split(|t| matches!(t, CssToken::Comma)) {
        let val = parse_value_tokens(group);
        let items: &[CssValue] = match &val {
            CssValue::List(l) => l.as_slice(),
            single => std::slice::from_ref(single),
        };
        let mut lengths = Vec::new();
        let mut color = current_color;
        let mut inset = false;
        for item in items {
            if let Some(px) = parse_px(item, em, root_fs, viewport) {
                lengths.push(px);
            } else if let CssValue::Color(c) = item {
                color = *c;
            } else if let CssValue::Keyword(k) = item
                && k == "inset"
            {
                inset = true;
            }
        }
        if lengths.len() >= 2 {
            shadows.push(BoxShadow {
                offset_x: lengths[0],
                offset_y: lengths[1],
                blur: lengths.get(2).copied().unwrap_or(0.0).max(0.0),
                spread: lengths.get(3).copied().unwrap_or(0.0),
                color,
                inset,
            });
        }
    }
    shadows
}

fn parse_transforms(
    tokens: &[CssToken],
    em: f64,
    root_fs: f64,
    viewport: Viewport,
) -> Vec<TransformOp> {
    let mut ops = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if let CssToken::Function(name) = &tokens[i] {
            let start = i + 1;
            let mut end = start;
            let mut depth = 1usize;
            while end < tokens.len() {
                match tokens[end] {
                    CssToken::Function(_) | CssToken::LeftParen => depth += 1,
                    CssToken::RightParen => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                end += 1;
            }
            let inner = &tokens[start..end];
            let val = parse_value_tokens(inner);
            let args: &[CssValue] = match &val {
                CssValue::List(l) => l.as_slice(),
                single => std::slice::from_ref(single),
            };
            match name.to_ascii_lowercase().as_str() {
                "translatex" => {
                    if let Some(d) = args
                        .first()
                        .and_then(|a| parse_dimension(a, em, root_fs, viewport))
                    {
                        ops.push(TransformOp::TranslateX(d));
                    }
                }
                "translatey" => {
                    if let Some(d) = args
                        .first()
                        .and_then(|a| parse_dimension(a, em, root_fs, viewport))
                    {
                        ops.push(TransformOp::TranslateY(d));
                    }
                }
                "translate" => {
                    let dx = args
                        .first()
                        .and_then(|a| parse_dimension(a, em, root_fs, viewport))
                        .unwrap_or(Dimension::Px(0.0));
                    let dy = args
                        .get(1)
                        .and_then(|a| parse_dimension(a, em, root_fs, viewport))
                        .unwrap_or(Dimension::Px(0.0));
                    ops.push(TransformOp::Translate(dx, dy));
                }
                "scale" => {
                    let sx = match args.first() {
                        Some(CssValue::Number(n)) => *n,
                        _ => 1.0,
                    };
                    let sy = match args.get(1) {
                        Some(CssValue::Number(n)) => *n,
                        _ => sx,
                    };
                    ops.push(TransformOp::Scale(sx, sy));
                }
                "rotate" => {
                    for tok in inner {
                        if let CssToken::Dimension { value, unit, .. } = tok {
                            let deg = match unit.to_ascii_lowercase().as_str() {
                                "deg" => *value,
                                "rad" => value.to_degrees(),
                                "turn" => *value * 360.0,
                                _ => 0.0,
                            };
                            ops.push(TransformOp::Rotate(deg));
                            break;
                        }
                    }
                }
                _ => {}
            }
            i = end;
        }
        i += 1;
    }
    ops
}

fn parse_time_ms(tok: &CssToken) -> Option<f64> {
    if let CssToken::Dimension { value, unit, .. } = tok {
        match unit.to_ascii_lowercase().as_str() {
            "ms" => Some(*value),
            "s" => Some(*value * 1000.0),
            _ => None,
        }
    } else {
        None
    }
}

fn parse_transitions(tokens: &[CssToken]) -> Vec<TransitionSpec> {
    let mut specs = Vec::new();
    for group in tokens.split(|t| matches!(t, CssToken::Comma)) {
        let mut property = "all".to_string();
        let mut timing = "ease".to_string();
        let mut times = Vec::new();
        for tok in group {
            match tok {
                CssToken::Ident(s) => {
                    let l = s.to_ascii_lowercase();
                    if matches!(
                        l.as_str(),
                        "ease" | "linear" | "ease-in" | "ease-out" | "ease-in-out"
                    ) {
                        timing = l;
                    } else {
                        property = l;
                    }
                }
                _ => {
                    if let Some(ms) = parse_time_ms(tok) {
                        times.push(ms);
                    }
                }
            }
        }
        if !times.is_empty() {
            specs.push(TransitionSpec {
                property,
                duration_ms: times[0],
                timing,
                delay_ms: times.get(1).copied().unwrap_or(0.0),
            });
        }
    }
    specs
}

fn parse_animations(tokens: &[CssToken]) -> Vec<AnimationSpec> {
    let mut specs = Vec::new();
    for group in tokens.split(|t| matches!(t, CssToken::Comma)) {
        let mut name = String::new();
        let mut timing = "ease".to_string();
        let mut duration_ms = 0.0;
        let mut iteration_count = 1.0;
        for tok in group {
            match tok {
                CssToken::Ident(s) => {
                    let l = s.to_ascii_lowercase();
                    if matches!(
                        l.as_str(),
                        "ease" | "linear" | "ease-in" | "ease-out" | "ease-in-out"
                    ) {
                        timing = l;
                    } else if l == "infinite" {
                        iteration_count = f64::INFINITY;
                    } else if name.is_empty() {
                        name = s.clone();
                    }
                }
                CssToken::Number { value, .. } => iteration_count = *value,
                _ => {
                    if let Some(ms) = parse_time_ms(tok) {
                        duration_ms = ms;
                    }
                }
            }
        }
        if !name.is_empty() {
            specs.push(AnimationSpec {
                name,
                duration_ms,
                iteration_count,
                timing,
            });
        }
    }
    specs
}

fn apply_edges_shorthand(
    val: &CssValue,
    em: f64,
    root_fs: f64,
    viewport: Viewport,
    edges: &mut EdgeSizes,
) {
    let items: &[CssValue] = match val {
        CssValue::List(list) => list.as_slice(),
        single => std::slice::from_ref(single),
    };
    let nums: Vec<f64> = items
        .iter()
        .filter_map(|v| parse_px(v, em, root_fs, viewport))
        .collect();
    match nums.as_slice() {
        [a] => {
            edges.top = *a;
            edges.right = *a;
            edges.bottom = *a;
            edges.left = *a;
        }
        [v, h] => {
            edges.top = *v;
            edges.right = *h;
            edges.bottom = *v;
            edges.left = *h;
        }
        [t, h, b] => {
            edges.top = *t;
            edges.right = *h;
            edges.bottom = *b;
            edges.left = *h;
        }
        [t, r, b, l, ..] => {
            edges.top = *t;
            edges.right = *r;
            edges.bottom = *b;
            edges.left = *l;
        }
        [] => {}
    }
}

fn parse_border_style(val: &CssValue) -> Option<BorderStyle> {
    let CssValue::Keyword(k) = val else {
        return None;
    };
    match k.as_str() {
        "none" | "hidden" => Some(BorderStyle::None),
        "solid" => Some(BorderStyle::Solid),
        "dashed" => Some(BorderStyle::Dashed),
        "dotted" => Some(BorderStyle::Dotted),
        "double" => Some(BorderStyle::Double),
        _ => None,
    }
}

fn parse_border_side(
    val: &CssValue,
    em: f64,
    root_fs: f64,
    viewport: Viewport,
    current_color: Color,
) -> BorderSide {
    let items: &[CssValue] = match val {
        CssValue::List(list) => list.as_slice(),
        single => std::slice::from_ref(single),
    };
    let mut side = BorderSide {
        width: 3.0, // valeur CSS medium par défaut si style présent sans largeur
        style: BorderStyle::None,
        color: current_color,
    };
    let mut has_width = false;
    for item in items {
        if let Some(px) = parse_px(item, em, root_fs, viewport) {
            side.width = px.max(0.0);
            has_width = true;
        } else if let Some(bs) = parse_border_style(item) {
            side.style = bs;
        } else if let CssValue::Color(c) = item {
            side.color = *c;
        }
    }
    if side.style == BorderStyle::None && !has_width {
        side.width = 0.0;
    }
    side
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_html;

    fn find_tag(doc: &Document, tag: &str) -> NodeId {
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
    }

    #[test]
    fn cascade_specificity_important_and_inline() {
        let (doc, _) = parse_html(
            r#"<!DOCTYPE html>
            <html>
              <head>
                <style>
                  #box { color: blue; }
                  .card { color: green !important; }
                  div.card { background-color: yellow; }
                  div { color: red; background-color: silver; }
                </style>
              </head>
              <body>
                <div id="box" class="card" style="color: black; background-color: white;">hi</div>
              </body>
            </html>"#,
        );
        let tree = compute_styles(&doc, Viewport::default());
        let div_id = find_tag(&doc, "div");
        let s = tree.style(div_id).unwrap();

        // `!important` auteur bat inline normal et `#box`
        assert_eq!(s.color, Color::rgb(0, 128, 0));
        // inline normal bat `div.card`
        assert_eq!(s.background_color, Color::rgb(255, 255, 255));
    }

    #[test]
    fn inheritance_initial_unset_and_relative_units() {
        let (doc, _) = parse_html(
            r#"<!DOCTYPE html>
            <html style="font-size: 20px;">
              <body>
                <div style="color: navy; font-size: 2em; margin: 10px 20px 5px; border: 2px solid red;">
                  <p style="width: 50vh; padding: 1.5rem; margin: inherit; color: initial;">child</p>
                  <span>inherited</span>
                </div>
              </body>
            </html>"#,
        );
        let tree = compute_styles(
            &doc,
            Viewport {
                width: 1000.0,
                height: 800.0,
            },
        );
        let div_id = find_tag(&doc, "div");
        let p_id = find_tag(&doc, "p");
        let span_id = find_tag(&doc, "span");

        let div_s = tree.style(div_id).unwrap();
        assert_eq!(div_s.font_size, 40.0); // 2 * 20px
        assert_eq!(
            div_s.margin,
            EdgeSizes {
                top: 10.0,
                right: 20.0,
                bottom: 5.0,
                left: 20.0
            }
        );
        assert_eq!(div_s.border.top.width, 2.0);
        assert_eq!(div_s.border.top.style, BorderStyle::Solid);

        let p_s = tree.style(p_id).unwrap();
        assert_eq!(p_s.width, Dimension::Px(400.0)); // 50vh de 800
        assert_eq!(p_s.padding.top, 30.0); // 1.5 * 20px (root html)
        assert_eq!(p_s.margin.top, 10.0); // margin: inherit
        assert_eq!(p_s.color, Color::rgb(0, 0, 0)); // color: initial

        let span_s = tree.style(span_id).unwrap();
        assert_eq!(span_s.color, Color::rgb(0, 0, 128)); // hérité de div
        assert_eq!(span_s.font_size, 40.0); // hérité de div
        assert_eq!(span_s.margin, EdgeSizes::ZERO); // non hérité
    }

    #[test]
    fn user_agent_stylesheet_defaults() {
        let (doc, _) = parse_html(
            r#"<!DOCTYPE html>
            <html>
              <head><title>Page</title></head>
              <body>
                <h1>Titre</h1>
                <p>Texte <b>gras</b> et <i>italique</i></p>
              </body>
            </html>"#,
        );
        let tree = compute_styles(&doc, Viewport::default());

        assert_eq!(
            tree.style(find_tag(&doc, "head")).unwrap().display,
            Display::None
        );
        assert_eq!(
            tree.style(find_tag(&doc, "title")).unwrap().display,
            Display::None
        );

        let h1 = tree.style(find_tag(&doc, "h1")).unwrap();
        assert_eq!(h1.display, Display::Block);
        assert_eq!(h1.font_size, 32.0);
        assert_eq!(h1.font_weight, FontWeight::BOLD);

        assert_eq!(
            tree.style(find_tag(&doc, "p")).unwrap().display,
            Display::Block
        );
        assert_eq!(
            tree.style(find_tag(&doc, "b")).unwrap().font_weight,
            FontWeight::BOLD
        );
        assert_eq!(
            tree.style(find_tag(&doc, "i")).unwrap().font_style,
            FontStyle::Italic
        );
    }

    #[test]
    fn css3_variables_calc_grid_hsl_and_pseudo_elements() {
        let (doc, _) = parse_html(
            r#"<!DOCTYPE html>
            <html>
              <head>
                <style>
                  :root { --accent: hsl(240, 100%, 50%); --pad: 12px; }
                  .grid {
                    display: grid;
                    grid-template-columns: repeat(3, 1fr) 100px;
                    width: calc(100% - 20px);
                    min-width: clamp(100px, 250px, 300px);
                    padding: var(--pad);
                    color: var(--missing, crimson);
                    background-color: var(--accent);
                    box-sizing: border-box;
                    opacity: 0.75;
                    border-radius: 8px;
                    flex: 1 0 auto;
                  }
                  .grid::before {
                    content: ">> ";
                    color: gold;
                  }
                </style>
              </head>
              <body>
                <div class="grid">Item</div>
              </body>
            </html>"#,
        );
        let tree = compute_styles(&doc, Viewport::default());
        let div_id = find_tag(&doc, "div");
        let s = tree.style(div_id).unwrap();

        assert_eq!(s.display, Display::Grid);
        assert_eq!(
            s.grid_template_columns,
            vec![
                GridTrack::Fr(1.0),
                GridTrack::Fr(1.0),
                GridTrack::Fr(1.0),
                GridTrack::Px(100.0)
            ]
        );
        assert_eq!(
            s.width,
            Dimension::Calc {
                px: -20.0,
                percent: 100.0
            }
        );
        assert_eq!(s.min_width, Dimension::Px(250.0));
        assert_eq!(s.padding.top, 12.0);
        assert_eq!(s.color, Color::rgb(220, 20, 60)); // crimson fallback
        assert_eq!(s.background_color, Color::rgb(0, 0, 255)); // hsl(240, 100%, 50%)
        assert_eq!(s.box_sizing, BoxSizing::BorderBox);
        assert_eq!(s.opacity, 0.75);
        assert_eq!(s.border_radius, [8.0; 4]);
        assert_eq!(s.flex_grow, 1.0);
        assert_eq!(s.flex_shrink, 0.0);

        let before = tree.before_style(div_id).unwrap();
        assert_eq!(before.content.as_deref(), Some(">> "));
        assert_eq!(before.color, Color::rgb(255, 215, 0));
    }

    #[test]
    fn css3_animations_transforms_shadows_gradients_and_interactive_states() {
        let (doc, _) = parse_html(
            r#"<!DOCTYPE html>
            <html>
              <head>
                <style>
                  @font-face {
                    font-family: "ScarletSans";
                    src: url(/fonts/scarlet.woff2);
                    font-weight: bold;
                  }
                  @keyframes fadeIn {
                    from { opacity: 0; }
                    to { opacity: 1; }
                  }
                  button {
                    background-image: linear-gradient(90deg, red, blue);
                    box-shadow: 0px 4px 10px rgba(0, 0, 0, 0.5);
                    transform: translateX(10px) scale(1.2);
                    transition: opacity 250ms ease-in-out;
                    animation: fadeIn 1s linear infinite;
                    cursor: pointer;
                  }
                  button:hover {
                    opacity: 0.9;
                  }
                  p:nth-of-type(2) {
                    text-transform: uppercase;
                  }
                  @media (prefers-color-scheme: dark) {
                    body { background-color: black; }
                  }
                </style>
              </head>
              <body>
                <button>Go</button>
                <p>One</p>
                <p>Two</p>
              </body>
            </html>"#,
        );

        let btn_id = find_tag(&doc, "button");
        let ctx = StyleContext {
            viewport: Viewport::default(),
            interaction: InteractionState {
                hovered: Some(btn_id),
                focused: None,
                active: None,
            },
            dark_mode: true,
        };
        let tree = compute_styles_with_context(&doc, &[], &ctx);

        assert_eq!(tree.font_faces.len(), 1);
        assert_eq!(tree.font_faces[0].family, "ScarletSans");
        assert!(tree.keyframes.contains_key("fadeIn"));
        assert_eq!(
            tree.style(find_tag(&doc, "body")).unwrap().background_color,
            Color::rgb(0, 0, 0)
        );

        let btn = tree.style(btn_id).unwrap();
        assert_eq!(btn.opacity, 0.9); // :hover actif
        assert_eq!(btn.cursor, Cursor::Pointer);
        assert_eq!(btn.box_shadow.len(), 1);
        assert_eq!(btn.transform.len(), 2);
        assert_eq!(btn.transition.len(), 1);
        assert_eq!(btn.transition[0].duration_ms, 250.0);
        assert_eq!(btn.animation.len(), 1);
        assert_eq!(btn.animation[0].iteration_count, f64::INFINITY);
        assert!(matches!(
            btn.background_image,
            BackgroundImage::LinearGradient { .. }
        ));
    }
}
