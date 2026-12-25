//! Tasty patch: not part of upstream.
//! The layout, look and focus rules of egui 0.31 that Tasty keeps, and the upstream rules it follows.

use crate::{
    Area, Button, CentralPanel, Checkbox, Color32, Context, Event, Id, Image, Key, Modifiers,
    Order, Pos2, RawInput, Rect, ScrollArea, Sense, Shape, Spinner, Stroke, TextEdit, TextureId,
    Ui, Vec2, load::SizedTexture, vec2,
};

fn frame(ctx: &Context, events: Vec<Event>, mut add: impl FnMut(&mut Ui)) -> Vec<Shape> {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_pass(raw, |ctx| {
        ctx.root_ui(|ui| {
            CentralPanel::default().show(ui, |ui| add(ui));
        });
    });
    output.textures_delta.clear();
    output.shapes.into_iter().map(|s| s.shape).collect()
}

fn texts(shapes: &[Shape]) -> Vec<&str> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => Some(text.galley.text()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_stroke_does_not_change_the_size_of_a_button() {
    let ctx = Context::default();
    let mut sizes = Vec::new();
    frame(&ctx, vec![], |ui| {
        let stroke = Stroke::new(3.0, Color32::RED);
        sizes.push(ui.add(Button::new("text")).rect.size());
        sizes.push(ui.add(Button::new("text").stroke(stroke)).rect.size());
        sizes.push(ui.add(Button::new("text").stroke(Stroke::NONE)).rect.size());
    });
    assert_eq!(sizes[0], sizes[1]);
    assert_eq!(sizes[0], sizes[2]);
}

#[test]
fn a_hovered_checkbox_grows_by_the_expansion() {
    let ctx = Context::default();
    ctx.all_styles_mut(|style| style.visuals.widgets.hovered.expansion = 2.0);
    let fill = ctx.global_style().visuals.widgets.hovered.bg_fill;
    let size = ctx.global_style().spacing.icon_width;
    let mut checkbox = Rect::NOTHING;
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let events = if checkbox.is_positive() {
            vec![Event::PointerMoved(checkbox.center())]
        } else {
            vec![]
        };
        shapes = frame(&ctx, events, |ui| {
            checkbox = ui.add(Checkbox::new(&mut false, "text")).rect;
        });
    }
    let drawn = shapes.iter().find_map(|shape| match shape {
        Shape::Rect(shape) if shape.fill == fill => Some(shape.rect.size()),
        _ => None,
    });
    assert_eq!(drawn, Some(Vec2::splat(size + 4.0)));
}

#[test]
fn a_scroll_bar_takes_the_focus_by_tab() {
    let ctx = Context::default();
    let tab = Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    for events in [vec![], vec![], vec![tab], vec![]] {
        frame(&ctx, events, |ui| {
            ScrollArea::vertical()
                .max_height(50.0)
                .show(ui, |ui| ui.allocate_space(vec2(10.0, 500.0)));
        });
    }
    assert!(ctx.memory(|m| m.focused()).is_some());
}

#[test]
fn a_spinner_is_drawn_with_at_least_twenty_points() {
    let ctx = Context::default();
    let shapes = frame(&ctx, vec![], |ui| {
        ui.add(Spinner::new().size(16.0));
    });
    let points = shapes.iter().find_map(|shape| match shape {
        Shape::Path(path) => Some(path.points.len()),
        _ => None,
    });
    assert_eq!(points, Some(20));
}

/// What is typed into, or deleted from, a field with a hint text shows in the same pass.
#[test]
fn the_hint_text_follows_the_text_in_the_same_pass() {
    let ctx = Context::default();
    let id = Id::unique("field");
    let mut text = String::new();
    let mut pass = |events| {
        frame(&ctx, events, |ui| {
            ui.add(TextEdit::singleline(&mut text).id(id).hint_text("hint"));
        })
    };
    assert!(texts(&pass(vec![])).contains(&"hint"));
    ctx.memory_mut(|m| m.request_focus(id));
    pass(vec![]);
    assert!(texts(&pass(vec![Event::Text("a".to_owned())])).contains(&"a"));
    let delete = Event::Key {
        key: Key::Backspace,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    assert!(texts(&pass(vec![delete])).contains(&"hint"));
}

#[test]
fn disabled_and_weak_colors_can_fade_towards_the_background() {
    let ctx = Context::default();
    ctx.all_styles_mut(|style| {
        style.visuals.fade_towards_background = true;
        style.visuals.widgets.noninteractive.weak_bg_fill = Color32::BLACK;
    });
    let shapes = frame(&ctx, vec![], |ui| {
        ui.disable();
        ui.disable();
        ui.label("text");
        assert_eq!(
            ui.visuals().weak_text_color(),
            ui.visuals().gray_out(ui.visuals().text_color())
        );
    });
    let color = shapes.iter().find_map(|shape| match shape {
        Shape::Text(text) => Some(text.fallback_color),
        _ => None,
    });
    let visuals = &ctx.global_style().visuals;
    assert_eq!(color, Some(visuals.gray_out(visuals.text_color())));
}

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Tab goes from one widget to the next and never stops on the background of an area or a scroll area.
#[test]
fn tab_skips_the_background_of_areas_and_scroll_areas() {
    for movable in [false, true] {
        let ctx = Context::default();
        let mut buttons = Vec::new();
        let mut pass = |events| {
            ctx.run_pass(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    Area::new(Id::unique("area"))
                        .movable(movable)
                        .show(ctx, |ui| {
                            let first = ui.button("one").id;
                            let second = ScrollArea::vertical()
                                .max_height(40.0)
                                .show(ui, |ui| {
                                    let second = ui.button("two").id;
                                    ui.allocate_space(vec2(10.0, 200.0));
                                    second
                                })
                                .inner;
                            buttons = vec![first, second];
                        });
                },
            )
            .textures_delta
            .clear();
            (ctx.memory(|m| m.focused()), buttons.clone())
        };
        pass(vec![]);
        pass(vec![]);
        for stop in 0..2 {
            pass(vec![key(Key::Tab, Modifiers::NONE)]);
            let (focused, buttons) = pass(vec![]);
            assert_eq!(
                focused,
                Some(buttons[stop]),
                "movable: {movable}, stop {stop}"
            );
        }
    }
}

/// A held modifier does not stop Tab, the arrows and Escape from moving or releasing the focus.
#[test]
fn modifiers_do_not_change_the_focus_keys() {
    let second_focused = |event: Event| {
        let ctx = Context::default();
        let mut ids = Vec::new();
        for (pass, events) in [vec![], vec![], vec![event], vec![]]
            .into_iter()
            .enumerate()
        {
            frame(&ctx, events, |ui| {
                ids = vec![ui.button("one").id, ui.button("two").id];
            });
            if pass == 0 {
                ctx.memory_mut(|m| m.request_focus(ids[0]));
            }
        }
        (ctx.memory(|m| m.focused()), ids[1])
    };
    let (focused, second) = second_focused(key(Key::Tab, Modifiers::CTRL));
    assert_eq!(focused, Some(second));
    let (focused, second) = second_focused(key(Key::ArrowDown, Modifiers::ALT));
    assert_eq!(focused, Some(second));
    let (focused, _) = second_focused(key(Key::Escape, Modifiers::SHIFT));
    assert_eq!(focused, None);
}

/// Only the pass in which the widget gives up the focus, or the one after the focus moved away
/// between passes, reports it. A caller that commits on `lost_focus` commits once.
#[test]
fn lost_focus_is_reported_once() {
    let ctx = Context::default();
    let mut text = "text".to_owned();
    let mut pass = |events, focus: bool| {
        let mut lost = false;
        frame(&ctx, events, |ui| {
            let response = ui.add(TextEdit::singleline(&mut text));
            if focus {
                response.request_focus();
            }
            lost = response.lost_focus();
        });
        lost
    };
    pass(vec![], true);
    assert!(!pass(vec![], false));
    assert!(pass(vec![key(Key::Enter, Modifiers::NONE)], false));
    assert!(!pass(vec![], false));
    assert!(!pass(vec![], false));
}

#[test]
fn a_widget_in_a_non_interactable_area_is_hovered() {
    let ctx = Context::default();
    let widget = Rect::from_min_size(Pos2::new(50.0, 50.0), vec2(40.0, 20.0));
    for order in [Order::Middle, Order::Foreground, Order::Tooltip] {
        let mut hovered = false;
        for pass in 0..4 {
            let events = if pass == 1 {
                vec![Event::PointerMoved(widget.center())]
            } else {
                vec![]
            };
            frame(&ctx, events, |ui| {
                Area::new(Id::unique(("passive", order)))
                    .order(order)
                    .interactable(false)
                    .fixed_pos(widget.min)
                    .show(ui.ctx(), |ui| {
                        let (_, response) = ui.allocate_exact_size(widget.size(), Sense::hover());
                        hovered = response.hovered();
                    });
            });
        }
        // A tooltip lets the pointer through, or it would take the hover from its widget.
        assert_eq!(hovered, order != Order::Tooltip, "{order:?}");
    }
}

#[test]
fn an_image_is_painted_in_the_given_rectangle() {
    let ctx = Context::default();
    let rect = Rect::from_min_size(Pos2::new(21.5, 10.25), vec2(19.2, 19.2));
    let shapes = frame(&ctx, vec![], |ui| {
        let texture = SizedTexture::new(TextureId::User(1), rect.size());
        Image::new(texture).paint_at(ui, rect);
    });
    let images: Vec<Rect> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(shape) if shape.brush.is_some() => Some(shape.rect),
            _ => None,
        })
        .collect();
    assert_eq!(images, [rect]);
}

#[test]
fn selecting_text_keeps_its_color() {
    let ctx = Context::default();
    let text_color = Color32::from_rgb(1, 2, 3);
    let mut text = "abc def".to_owned();
    let mut colors = Vec::new();
    for pass in 0..4 {
        let events = if pass == 2 {
            vec![key(Key::A, Modifiers::COMMAND)]
        } else {
            vec![]
        };
        let shapes = frame(&ctx, events, |ui| {
            ui.visuals_mut().override_text_color = Some(text_color);
            ui.visuals_mut().selection.stroke.color = Color32::RED;
            ui.add(TextEdit::singleline(&mut text)).request_focus();
        });
        for shape in &shapes {
            if let Shape::Text(text) = shape {
                for row in &text.galley.rows {
                    let visuals = &row.visuals;
                    let range = visuals.glyph_vertex_range.clone();
                    let glyphs = &visuals.mesh.vertices[range];
                    colors.extend(glyphs.iter().map(|vertex| vertex.color));
                }
            }
        }
    }
    assert!(!colors.is_empty());
    assert!(!colors.contains(&Color32::RED), "{colors:?}");
}

#[test]
fn a_container_shows_no_tooltip_over_its_child() {
    let ctx = Context::default();
    let mut tip = false;
    let mut child = Rect::NOTHING;
    for pass in 0..120 {
        let events = if pass == 1 {
            vec![Event::PointerMoved(child.center())]
        } else {
            vec![]
        };
        let shapes = frame(&ctx, events, |ui| {
            let row = ui.horizontal(|ui| child = ui.button("child").rect);
            row.response.on_hover_text("row");
        });
        tip |= texts(&shapes).contains(&"row");
    }
    assert!(!tip);
}
