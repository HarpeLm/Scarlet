use crate::css::{BorderStyle, Color};
use crate::layout::{BoxType, LayoutBox, Rect};

/// Commande de peinture élémentaire dans la `DisplayList`.
#[derive(Debug, Clone, PartialEq)]
pub enum DisplayCommand {
    SolidRect {
        rect: Rect,
        color: Color,
    },
    Border {
        rect: Rect,
        color: Color,
        top: f64,
        right: f64,
        bottom: f64,
        left: f64,
    },
    Text {
        text: String,
        x: f64,
        y: f64,
        font_size: f64,
        color: Color,
    },
}

/// Liste ordonnée de commandes graphiques prêtes à être rastérisées.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DisplayList {
    pub commands: Vec<DisplayCommand>,
}

/// Construit une `DisplayList` ordonnée selon les *stacking contexts* (`z-index`).
pub fn build_display_list(root: &LayoutBox) -> DisplayList {
    let mut items: Vec<(i32, usize, Vec<DisplayCommand>)> = Vec::new();
    let mut order = 0usize;
    collect_paint_layers(root, 0, &mut order, &mut items);

    // Tri stable par (z_index, ordre_arbre)
    items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let mut commands = Vec::new();
    for (_, _, layer_cmds) in items {
        commands.extend(layer_cmds);
    }
    DisplayList { commands }
}

fn collect_paint_layers(
    layout_box: &LayoutBox,
    inherited_z: i32,
    order: &mut usize,
    layers: &mut Vec<(i32, usize, Vec<DisplayCommand>)>,
) {
    let z = layout_box.style.z_index.unwrap_or(inherited_z);
    let my_order = *order;
    *order += 1;

    let mut cmds = Vec::new();
    paint_background(layout_box, &mut cmds);
    paint_borders(layout_box, &mut cmds);
    paint_text(layout_box, &mut cmds);

    if !cmds.is_empty() {
        layers.push((z, my_order, cmds));
    }

    for child in &layout_box.children {
        collect_paint_layers(child, z, order, layers);
    }
}

fn paint_background(layout_box: &LayoutBox, cmds: &mut Vec<DisplayCommand>) {
    let bg = layout_box.style.background_color;
    if bg.a == 0 {
        return;
    }
    let rect = layout_box.dimensions.border_box();
    if rect.width > 0.0 && rect.height > 0.0 {
        cmds.push(DisplayCommand::SolidRect { rect, color: bg });
    }
}

fn paint_borders(layout_box: &LayoutBox, cmds: &mut Vec<DisplayCommand>) {
    let b = &layout_box.style.border;
    let rect = layout_box.dimensions.border_box();
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }

    let has_top = b.top.style != BorderStyle::None && b.top.width > 0.0;
    let has_right = b.right.style != BorderStyle::None && b.right.width > 0.0;
    let has_bottom = b.bottom.style != BorderStyle::None && b.bottom.width > 0.0;
    let has_left = b.left.style != BorderStyle::None && b.left.width > 0.0;

    if !(has_top || has_right || has_bottom || has_left) {
        return;
    }

    let color = if has_top {
        b.top.color
    } else if has_right {
        b.right.color
    } else if has_bottom {
        b.bottom.color
    } else {
        b.left.color
    };

    cmds.push(DisplayCommand::Border {
        rect,
        color,
        top: if has_top { b.top.width } else { 0.0 },
        right: if has_right { b.right.width } else { 0.0 },
        bottom: if has_bottom { b.bottom.width } else { 0.0 },
        left: if has_left { b.left.width } else { 0.0 },
    });
}

fn paint_text(layout_box: &LayoutBox, cmds: &mut Vec<DisplayCommand>) {
    if let BoxType::Text { fragments, .. } = &layout_box.box_type {
        for frag in fragments {
            if !frag.text.trim().is_empty() {
                cmds.push(DisplayCommand::Text {
                    text: frag.text.clone(),
                    x: frag.x,
                    y: frag.y,
                    font_size: layout_box.style.font_size,
                    color: layout_box.style.color,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::{Viewport, compute_styles};
    use crate::layout::{build_layout_tree, layout_tree};
    use crate::parse_html;

    #[test]
    fn orders_display_list_by_z_index() {
        let (doc, _) = parse_html(
            r#"<!DOCTYPE html>
            <html>
              <body style="margin: 0;">
                <div style="width: 50px; height: 50px; background-color: red; z-index: 10;"></div>
                <div style="width: 50px; height: 50px; background-color: blue; z-index: 1;"></div>
              </body>
            </html>"#,
        );
        let styled = compute_styles(
            &doc,
            Viewport {
                width: 200.0,
                height: 200.0,
            },
        );
        let mut layout = build_layout_tree(&doc, &styled).unwrap();
        layout_tree(
            &mut layout,
            Viewport {
                width: 200.0,
                height: 200.0,
            },
        );

        let dl = build_display_list(&layout);
        assert_eq!(dl.commands.len(), 2);
        // z-index: 1 (blue) doit être peint avant z-index: 10 (red)
        assert_eq!(
            dl.commands[0],
            DisplayCommand::SolidRect {
                rect: Rect {
                    x: 0.0,
                    y: 50.0,
                    width: 50.0,
                    height: 50.0
                },
                color: Color::rgb(0, 0, 255)
            }
        );
        assert_eq!(
            dl.commands[1],
            DisplayCommand::SolidRect {
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 50.0,
                    height: 50.0
                },
                color: Color::rgb(255, 0, 0)
            }
        );
    }
}
