use crate::css::{
    AlignItems, Dimension, EdgeSizes, FlexDirection, FlexWrap, JustifyContent, Position, TextAlign,
    Viewport,
};
use crate::layout::box_model::{BoxType, Dimensions, LayoutBox, Rect, TextFragment};

/// Calcule les coordonnées et dimensions de tout le Layout Tree pour un viewport donné.
pub fn layout_tree(root: &mut LayoutBox, viewport: Viewport) {
    let containing = Dimensions {
        content: Rect {
            x: 0.0,
            y: 0.0,
            width: viewport.width,
            height: 0.0,
        },
        ..Default::default()
    };
    layout_box(root, &containing, viewport);
}

fn layout_box(layout_box: &mut LayoutBox, containing: &Dimensions, viewport: Viewport) {
    match layout_box.box_type {
        BoxType::Block(_) | BoxType::InlineBlock(_) | BoxType::AnonymousBlock => {
            layout_block(layout_box, containing, viewport);
        }
        BoxType::Flex(_) => {
            layout_flex(layout_box, containing, viewport);
        }
        BoxType::Inline(_) | BoxType::Text { .. } => {
            // Les boîtes inline sont mises en page dans leur conteneur bloc / anonyme parent.
        }
    }
}

fn resolve_dim(dim: Dimension, ref_len: f64) -> Option<f64> {
    match dim {
        Dimension::Auto => None,
        Dimension::Px(px) => Some(px),
        Dimension::Percent(p) => Some(ref_len * (p / 100.0)),
        Dimension::Calc { px, percent } => Some(ref_len * (percent / 100.0) + px),
    }
}

fn border_edges(layout_box: &LayoutBox) -> EdgeSizes {
    let b = &layout_box.style.border;
    EdgeSizes {
        top: b.top.width,
        right: b.right.width,
        bottom: b.bottom.width,
        left: b.left.width,
    }
}

fn layout_block(layout_box: &mut LayoutBox, containing: &Dimensions, viewport: Viewport) {
    calculate_block_width(layout_box, containing);
    calculate_block_position(layout_box, containing);

    if matches!(layout_box.box_type, BoxType::AnonymousBlock) {
        layout_inline_contents(layout_box, viewport);
    } else {
        layout_block_children(layout_box, viewport);
    }

    calculate_block_height(layout_box, containing);
}

fn calculate_block_width(layout_box: &mut LayoutBox, containing: &Dimensions) {
    let style = &layout_box.style;
    let border = border_edges(layout_box);
    let padding = style.padding;
    let mut margin = style.margin;

    let total_non_content =
        padding.left + padding.right + border.left + border.right + margin.left + margin.right;

    let mut width = match resolve_dim(style.width, containing.content.width) {
        Some(w) => w,
        None => (containing.content.width - total_non_content).max(0.0),
    };

    if let Some(min_w) = resolve_dim(style.min_width, containing.content.width) {
        width = width.max(min_w);
    }
    if let Some(max_w) = resolve_dim(style.max_width, containing.content.width) {
        width = width.min(max_w);
    }

    // Centrage horizontal si width explicite et surplus disponible (simplifié)
    let underflow = containing.content.width - width - total_non_content;
    if style.width != Dimension::Auto
        && underflow > 0.0
        && margin.left == 0.0
        && margin.right == 0.0
    {
        // Conserver les marges à 0 sauf si un comportement spécifique est requis.
    } else {
        let _ = underflow;
    }

    margin.left = style.margin.left;
    margin.right = style.margin.right;

    layout_box.dimensions.content.width = width;
    layout_box.dimensions.padding = padding;
    layout_box.dimensions.border = border;
    layout_box.dimensions.margin = margin;
}

fn calculate_block_position(layout_box: &mut LayoutBox, containing: &Dimensions) {
    let d = &mut layout_box.dimensions;
    d.margin.top = layout_box.style.margin.top;
    d.margin.bottom = layout_box.style.margin.bottom;

    d.content.x = containing.content.x + d.margin.left + d.border.left + d.padding.left;
    d.content.y = containing.content.y
        + containing.content.height
        + d.margin.top
        + d.border.top
        + d.padding.top;
}

fn layout_block_children(layout_box: &mut LayoutBox, viewport: Viewport) {
    let mut prev_margin_bottom = 0.0f64;
    let mut has_inflow_child = false;

    for child in &mut layout_box.children {
        let is_out_of_flow = matches!(child.style.position, Position::Absolute | Position::Fixed);

        if is_out_of_flow {
            let mut abs_containing = layout_box.dimensions;
            if child.style.position == Position::Fixed {
                abs_containing = Dimensions {
                    content: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: viewport.width,
                        height: viewport.height,
                    },
                    ..Default::default()
                };
            } else {
                abs_containing.content.height = 0.0;
            }
            layout_box_dispatch(child, &abs_containing, viewport);
            continue;
        }

        let mut child_containing = layout_box.dimensions;
        // Fusion des marges verticales adjacentes (margin collapsing)
        if has_inflow_child {
            let collapsed_overlap = prev_margin_bottom.min(child.style.margin.top).max(0.0);
            child_containing.content.height -= collapsed_overlap;
        }

        layout_box_dispatch(child, &child_containing, viewport);
        let child_margin_h = child.dimensions.margin_box().height;
        if has_inflow_child {
            let collapsed_overlap = prev_margin_bottom.min(child.dimensions.margin.top).max(0.0);
            layout_box.dimensions.content.height += child_margin_h - collapsed_overlap;
        } else {
            layout_box.dimensions.content.height += child_margin_h;
        }

        prev_margin_bottom = child.dimensions.margin.bottom;
        has_inflow_child = true;
    }
}

fn layout_box_dispatch(child: &mut LayoutBox, containing: &Dimensions, viewport: Viewport) {
    layout_box(child, containing, viewport);
}

fn calculate_block_height(layout_box: &mut LayoutBox, containing: &Dimensions) {
    let style = &layout_box.style;
    if let Some(h) = resolve_dim(style.height, containing.content.height) {
        layout_box.dimensions.content.height = h;
    }
    if let Some(min_h) = resolve_dim(style.min_height, containing.content.height) {
        layout_box.dimensions.content.height = layout_box.dimensions.content.height.max(min_h);
    }
    if let Some(max_h) = resolve_dim(style.max_height, containing.content.height) {
        layout_box.dimensions.content.height = layout_box.dimensions.content.height.min(max_h);
    }
}

/// Mise en page inline + retour à la ligne automatique (*line breaking*) pour texte et inline-block.
fn layout_inline_contents(container: &mut LayoutBox, viewport: Viewport) {
    let origin_x = container.dimensions.content.x;
    let origin_y = container.dimensions.content.y;
    let max_width = container.dimensions.content.width.max(1.0);
    let text_align = container.style.text_align;

    let mut cursor_x = 0.0f64;
    let mut cursor_y = 0.0f64;
    let mut line_height = container.style.line_height.max(16.0);

    for child in &mut container.children {
        layout_inline_node(
            child,
            origin_x,
            origin_y,
            max_width,
            text_align,
            &mut cursor_x,
            &mut cursor_y,
            &mut line_height,
            viewport,
        );
    }

    if cursor_x > 0.0 || !container.children.is_empty() {
        container.dimensions.content.height = cursor_y + line_height;
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_inline_node(
    node: &mut LayoutBox,
    origin_x: f64,
    origin_y: f64,
    max_width: f64,
    text_align: TextAlign,
    cursor_x: &mut f64,
    cursor_y: &mut f64,
    line_height: &mut f64,
    viewport: Viewport,
) {
    match &mut node.box_type {
        BoxType::Text {
            text, fragments, ..
        } => {
            fragments.clear();
            let font_size = node.style.font_size.max(8.0);
            let char_w = font_size * 0.58;
            let lh = node.style.line_height.max(font_size * 1.2);
            *line_height = line_height.max(lh);

            let mut current_line = String::new();
            let mut line_start_x = *cursor_x;

            for word in text.split_inclusive(' ') {
                let word_w = word.chars().count() as f64 * char_w;
                if *cursor_x > 0.0 && *cursor_x + word_w > max_width {
                    if !current_line.is_empty() {
                        let w = current_line.chars().count() as f64 * char_w;
                        let x = align_x(origin_x, line_start_x, w, max_width, text_align);
                        fragments.push(TextFragment {
                            text: std::mem::take(&mut current_line),
                            x,
                            y: origin_y + *cursor_y,
                            width: w,
                            height: lh,
                        });
                    }
                    *cursor_x = 0.0;
                    *cursor_y += *line_height;
                    line_start_x = 0.0;
                }
                current_line.push_str(word);
                *cursor_x += word_w;
            }

            if !current_line.is_empty() {
                let w = current_line.chars().count() as f64 * char_w;
                let x = align_x(origin_x, line_start_x, w, max_width, text_align);
                fragments.push(TextFragment {
                    text: current_line,
                    x,
                    y: origin_y + *cursor_y,
                    width: w,
                    height: lh,
                });
            }
        }
        BoxType::Inline(_) => {
            let align = node.style.text_align;
            for child in &mut node.children {
                layout_inline_node(
                    child,
                    origin_x,
                    origin_y,
                    max_width,
                    align,
                    cursor_x,
                    cursor_y,
                    line_height,
                    viewport,
                );
            }
        }
        BoxType::InlineBlock(_) => {
            let mut ib_containing = Dimensions {
                content: Rect {
                    x: origin_x + *cursor_x,
                    y: origin_y + *cursor_y,
                    width: max_width,
                    height: 0.0,
                },
                ..Default::default()
            };
            layout_block(node, &ib_containing, viewport);
            let box_w = node.dimensions.margin_box().width;
            let box_h = node.dimensions.margin_box().height;
            if *cursor_x > 0.0 && *cursor_x + box_w > max_width {
                *cursor_x = 0.0;
                *cursor_y += *line_height;
                ib_containing.content.x = origin_x;
                ib_containing.content.y = origin_y + *cursor_y;
                layout_block(node, &ib_containing, viewport);
            }
            *cursor_x += box_w;
            *line_height = line_height.max(box_h);
        }
        _ => {}
    }
}

fn align_x(origin_x: f64, line_x: f64, width: f64, max_width: f64, align: TextAlign) -> f64 {
    if line_x > 0.0 {
        return origin_x + line_x;
    }
    match align {
        TextAlign::Left | TextAlign::Justify => origin_x,
        TextAlign::Center => origin_x + ((max_width - width).max(0.0) / 2.0),
        TextAlign::Right => origin_x + (max_width - width).max(0.0),
    }
}

/// Mise en page Flexbox (`row`/`column`, `justify-content`, `align-items`, `gap`, `flex-wrap`).
fn layout_flex(container: &mut LayoutBox, containing: &Dimensions, viewport: Viewport) {
    calculate_block_width(container, containing);
    calculate_block_position(container, containing);

    let is_row = matches!(
        container.style.flex_direction,
        FlexDirection::Row | FlexDirection::RowReverse
    );
    let is_reverse = matches!(
        container.style.flex_direction,
        FlexDirection::RowReverse | FlexDirection::ColumnReverse
    );
    let gap = container.style.gap;
    let avail_main = if is_row {
        container.dimensions.content.width
    } else {
        resolve_dim(container.style.height, containing.content.height).unwrap_or(viewport.height)
    };

    // 1. Mesurer chaque flex item avec sa largeur naturelle
    let item_containing = Dimensions {
        content: Rect {
            x: container.dimensions.content.x,
            y: container.dimensions.content.y,
            width: if is_row && container.children.len() > 1 {
                (container.dimensions.content.width / container.children.len() as f64).max(1.0)
            } else {
                container.dimensions.content.width
            },
            height: 0.0,
        },
        ..Default::default()
    };

    for child in &mut container.children {
        if matches!(child.box_type, BoxType::Text { .. }) {
            let mut anon = LayoutBox::new(BoxType::AnonymousBlock, child.style.clone());
            anon.children.push(child.clone());
            layout_block(&mut anon, &item_containing, viewport);
            *child = anon;
        } else {
            layout_box(child, &item_containing, viewport);
        }
    }

    // 2. Découper en lignes selon `flex-wrap`
    let wrap = container.style.flex_wrap != FlexWrap::Nowrap;
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut current_line = Vec::new();
    let mut line_main_used = 0.0f64;

    for (idx, child) in container.children.iter().enumerate() {
        let mb = child.dimensions.margin_box();
        let item_main = if is_row { mb.width } else { mb.height };
        let needed = if current_line.is_empty() {
            item_main
        } else {
            line_main_used + gap + item_main
        };
        if wrap && !current_line.is_empty() && needed > avail_main {
            lines.push(std::mem::take(&mut current_line));
            line_main_used = item_main;
        } else {
            line_main_used = needed;
        }
        current_line.push(idx);
    }
    if !current_line.is_empty() {
        lines.push(current_line);
    }

    // 3. Positionner chaque ligne selon `justify-content` et `align-items`
    let mut cross_cursor = 0.0f64;
    for mut line in lines {
        if is_reverse {
            line.reverse();
        }
        let count = line.len();
        let total_items_main: f64 = line
            .iter()
            .map(|&i| {
                let mb = container.children[i].dimensions.margin_box();
                if is_row { mb.width } else { mb.height }
            })
            .sum();
        let total_gaps = gap * count.saturating_sub(1) as f64;
        let free_space = (avail_main - total_items_main - total_gaps).max(0.0);

        let (mut main_cursor, step_gap) = match container.style.justify_content {
            JustifyContent::FlexStart => (0.0, gap),
            JustifyContent::FlexEnd => (free_space, gap),
            JustifyContent::Center => (free_space / 2.0, gap),
            JustifyContent::SpaceBetween => {
                if count > 1 {
                    (0.0, gap + free_space / (count - 1) as f64)
                } else {
                    (0.0, gap)
                }
            }
            JustifyContent::SpaceAround => {
                let pad = free_space / count as f64;
                (pad / 2.0, gap + pad)
            }
            JustifyContent::SpaceEvenly => {
                let pad = free_space / (count + 1) as f64;
                (pad, gap + pad)
            }
        };

        let line_cross_max: f64 = line
            .iter()
            .map(|&i| {
                let mb = container.children[i].dimensions.margin_box();
                if is_row { mb.height } else { mb.width }
            })
            .fold(0.0, f64::max);

        for &idx in &line {
            let child = &mut container.children[idx];
            let mb = child.dimensions.margin_box();
            let item_main = if is_row { mb.width } else { mb.height };
            let item_cross = if is_row { mb.height } else { mb.width };

            let cross_offset = match container.style.align_items {
                AlignItems::FlexStart | AlignItems::Baseline | AlignItems::Stretch => 0.0,
                AlignItems::Center => (line_cross_max - item_cross).max(0.0) / 2.0,
                AlignItems::FlexEnd => (line_cross_max - item_cross).max(0.0),
            };

            let target_x = if is_row {
                container.dimensions.content.x + main_cursor
            } else {
                container.dimensions.content.x + cross_cursor + cross_offset
            };
            let target_y = if is_row {
                container.dimensions.content.y + cross_cursor + cross_offset
            } else {
                container.dimensions.content.y + main_cursor
            };

            let dx = target_x - mb.x;
            let dy = target_y - mb.y;
            translate_subtree(child, dx, dy);

            if is_row && container.style.align_items == AlignItems::Stretch {
                let extra = line_cross_max - mb.height;
                if extra > 0.0 && child.style.height == Dimension::Auto {
                    child.dimensions.content.height += extra;
                }
            }

            main_cursor += item_main + step_gap;
        }

        cross_cursor += line_cross_max + gap;
    }

    container.dimensions.content.height = cross_cursor.saturating_sub_f64(gap);
    calculate_block_height(container, containing);
}

trait SaturatingSubF64 {
    fn saturating_sub_f64(self, rhs: f64) -> f64;
}

impl SaturatingSubF64 for f64 {
    fn saturating_sub_f64(self, rhs: f64) -> f64 {
        (self - rhs).max(0.0)
    }
}

fn translate_subtree(node: &mut LayoutBox, dx: f64, dy: f64) {
    if dx == 0.0 && dy == 0.0 {
        return;
    }
    node.dimensions.content.x += dx;
    node.dimensions.content.y += dy;
    if let BoxType::Text { fragments, .. } = &mut node.box_type {
        for frag in fragments {
            frag.x += dx;
            frag.y += dy;
        }
    }
    for child in &mut node.children {
        translate_subtree(child, dx, dy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::{Viewport, compute_styles};
    use crate::layout::box_model::build_layout_tree;
    use crate::parse_html;

    #[test]
    fn lays_out_blocks_and_collapses_margins() {
        let (doc, _) = parse_html(
            r#"<!DOCTYPE html>
            <html>
              <body style="margin: 0;">
                <div style="width: 200px; height: 40px; margin-bottom: 20px;"></div>
                <div style="width: 200px; height: 30px; margin-top: 10px;"></div>
              </body>
            </html>"#,
        );
        let styled = compute_styles(
            &doc,
            Viewport {
                width: 800.0,
                height: 600.0,
            },
        );
        let mut root = build_layout_tree(&doc, &styled).unwrap();
        layout_tree(
            &mut root,
            Viewport {
                width: 800.0,
                height: 600.0,
            },
        );

        // body -> [div1, div2]
        let body = &root.children[0];
        let div1 = &body.children[0];
        let div2 = &body.children[1];
        assert_eq!(div1.dimensions.content.y, 0.0);
        // 40px + max(20, 10) = 60px
        assert_eq!(div2.dimensions.content.y, 60.0);
    }

    #[test]
    fn lays_out_flexbox_justify_center_with_gap() {
        let (doc, _) = parse_html(
            r#"<!DOCTYPE html>
            <html>
              <body style="margin: 0;">
                <div style="display: flex; width: 300px; justify-content: center; gap: 20px;">
                  <div style="width: 40px; height: 20px;"></div>
                  <div style="width: 40px; height: 20px;"></div>
                </div>
              </body>
            </html>"#,
        );
        let styled = compute_styles(
            &doc,
            Viewport {
                width: 800.0,
                height: 600.0,
            },
        );
        let mut root = build_layout_tree(&doc, &styled).unwrap();
        layout_tree(
            &mut root,
            Viewport {
                width: 800.0,
                height: 600.0,
            },
        );

        let flex = &root.children[0].children[0];
        let c1 = &flex.children[0];
        let c2 = &flex.children[1];
        // free_space = 300 - (40 + 40 + 20) = 200 -> start at 100
        assert_eq!(c1.dimensions.content.x, 100.0);
        assert_eq!(c2.dimensions.content.x, 160.0);
    }
}
