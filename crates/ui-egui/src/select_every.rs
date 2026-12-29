//! Select Every Nth Item (#18111): a small window that thins out the selection. Step, start and
//! direction show at once in the view, as the selection they would leave; OK keeps it, Cancel and
//! Esc bring back what was selected. Picking something else closes the window and keeps the pick.

use serde_json::json;
use solidcraft_engine::Sel;

use crate::{SolveApp, ui_kit};

const CMD: &str = "select.every_nth";

/// The open window.
#[derive(Clone)]
pub struct EveryNth {
    /// What was selected when it opened.
    picked: Picks,
    /// How many items those are.
    count: usize,
    /// What it left selected: another selection means the user picked something.
    shown: Picks,
    /// The design it was opened in (`Session::uid`).
    design: u64,
    step: String,
    start: String,
    reverse: bool,
    /// Why the values typed select nothing.
    error: Option<String>,
}

/// A selection: the items named, or every shown body as the one scope Select All keeps.
#[derive(Clone, PartialEq)]
struct Picks {
    items: Vec<Sel>,
    all_bodies: bool,
}

impl Picks {
    fn of(app: &SolveApp) -> Self {
        Self { items: app.session.selection.clone(), all_bodies: app.session.all_bodies_selected() }
    }

    /// Select them again; items that a change of the design took away can't be.
    fn restore(&self, app: &mut SolveApp) {
        if self.all_bodies {
            app.session.clear_selection();
            app.session.selection_all_bodies = true;
        } else if app.session.execute("select.set", &json!({ "items": self.items })).is_err() {
            app.session.clear_selection();
        }
    }
}

impl EveryNth {
    /// Whether what it left selected still is, in the design it was opened in.
    fn stands(&self, app: &SolveApp) -> bool {
        self.design == app.session.uid && self.shown == Picks::of(app)
    }
}

/// Close it and bring back what was selected when it opened; another pick made since stays.
/// Whether it was open and brought something back.
pub fn cancel(app: &mut SolveApp) -> bool {
    let Some(window) = app.every_nth.take().filter(|window| window.stands(app)) else { return false };
    window.picked.restore(app);
    true
}

/// Open it on the selection, or say that two items are needed.
pub fn open(app: &mut SolveApp) {
    // Started again while it is open, it starts over from the same picks.
    cancel(app);
    let count = app.session.selected_items().map_or(0, |items| items.len());
    if count < 2 {
        app.set_status(tr!(app, "ui.every_nth.needs_items").to_string(), true);
        return;
    }
    let picked = Picks::of(app);
    let mut window =
        EveryNth { shown: picked.clone(), picked, count, design: app.session.uid, step: "2".into(), start: "1".into(), reverse: false, error: None };
    apply(app, &mut window);
    app.every_nth = Some(window);
}

/// A field's whole number, parameters and expressions included.
fn number(app: &SolveApp, text: &str) -> Option<f64> {
    app.session.doc.eval(text.trim(), solidcraft_engine::doc::expr::Kind::Unitless).ok()
}

/// Select what the window's values leave of the picks; all of them while a value is refused.
fn apply(app: &mut SolveApp, window: &mut EveryNth) {
    let whole = |text: &str| number(app, text).filter(|x| x.fract() == 0.0 && (1.0..=1e6).contains(x)).map(|x| x as u64);
    let values = whole(&window.step).zip(whole(&window.start));
    window.picked.restore(app);
    window.error = match values {
        Some((step, start)) => app.session.execute(CMD, &json!({"step": step, "start": start, "reverse": window.reverse})).is_err(),
        None => true,
    }
    .then(|| tr!("ui.every_nth.invalid", count = &window.count.to_string()).to_string());
    window.shown = Picks::of(app);
}

pub fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(mut window) = app.every_nth.take() else { return };
    if !window.stands(app) {
        return;
    }
    let count = window.count as i64;
    let before = (window.step.clone(), window.start.clone(), window.reverse);
    let kept = tr!("ui.every_nth.kept", kept = &window.shown.items.len().to_string(), count = &count.to_string()).to_string();
    let title = solidcraft_ui_text::tr_command(CMD, "Select Every Nth Item").to_string();
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("sc_every_nth"), "select", &title).show(ctx, window.error.is_none(), |ui| {
        let eval = |text: &str| number(app, text);
        ui_kit::row(ui, tr!(app, "ui.every_nth.step"), |ui| {
            ui_kit::count_field(ui, &mut window.step, &ui_kit::Count { min: 2, max: count, eval: &eval });
        });
        ui_kit::row(ui, tr!(app, "ui.every_nth.start"), |ui| {
            ui_kit::count_field(ui, &mut window.start, &ui_kit::Count { min: 1, max: count, eval: &eval });
        });
        ui_kit::checkbox(ui, tr!(app, "ui.every_nth.reverse"), &mut window.reverse);
        match &window.error {
            Some(error) => ui_kit::text(ui, error, ui_kit::Text::Error("every_nth_invalid")),
            None => ui_kit::text(ui, &kept, ui_kit::Text::Note("every_nth_kept")),
        };
    });
    // First, so OK in the same frame as a change keeps what the values now say.
    if before != (window.step.clone(), window.start.clone(), window.reverse) {
        apply(app, &mut window);
        ctx.request_repaint();
    }
    if action == ui_kit::Action::Ok && window.error.is_none() {
        return;
    }
    if closed || action == ui_kit::Action::Cancel {
        window.picked.restore(app);
        return;
    }
    app.every_nth = Some(window);
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use solidcraft_engine::Sel;

    use crate::scenario::Harness;

    /// The block's side faces, picked left, right, front, back: a ring of four.
    fn sides(h: &mut Harness) -> Vec<Sel> {
        let sides = [[0.0, 5.0, 2.5], [20.0, 5.0, 2.5], [10.0, 0.0, 2.5], [10.0, 10.0, 2.5]];
        let items: Vec<Value> = sides.iter().map(|at| json!({"type": "face", "body": "Block", "point": at})).collect();
        h.app.run("select.set", json!({ "items": items })).unwrap();
        h.app.session.selection.clone()
    }

    fn type_into(h: &mut Harness, field: &str, text: &str) {
        h.step(&json!({"click": {"handle": format!("dialog:{field}")}})).unwrap();
        h.step(&json!({"key": "A", "cmd": true})).unwrap();
        h.step(&json!({"text": text})).unwrap();
        h.frames(3);
    }

    /// #18111: what is typed shows at once as the selection, OK keeps it, Cancel brings back what
    /// was selected, and another pick closes the window.
    #[test]
    fn the_window_thins_out_the_selection_as_it_is_typed() {
        let mut h = Harness::new();
        h.app.run("solid.box", json!({"corner": [0, 0, 0], "length": 20, "width": 10, "height": 5, "body_name": "Block"})).unwrap();
        let undo = h.app.session.undo.len();
        let picked = sides(&mut h);
        h.app.start("select.every_nth");
        h.frames(3);
        assert_eq!(h.app.session.selection, [picked[0].clone(), picked[1].clone()], "every other side, from the first one picked");
        assert!(h.widget("2 of 4 stay selected.").is_some());
        type_into(&mut h, "Every", "3");
        assert_eq!(h.app.session.selection, [picked[0].clone(), picked[3].clone()]);
        h.step(&json!({"widget": "Other direction"})).unwrap();
        h.frames(3);
        assert_eq!(h.app.session.selection, [picked[0].clone(), picked[2].clone()]);
        // A start that isn't there: everything stays selected, and OK can't be pressed.
        type_into(&mut h, "Start at", "5");
        assert_eq!(h.app.session.selection, picked);
        h.step(&json!({"click": {"handle": "dialog:cancel"}})).unwrap();
        h.frames(2);
        assert!(h.app.every_nth.is_none());
        assert_eq!(h.app.session.selection, picked);

        h.app.start("select.every_nth");
        h.frames(3);
        type_into(&mut h, "Start at", "2");
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.frames(2);
        assert!(h.app.every_nth.is_none());
        assert_eq!(h.app.session.selection, [picked[2].clone(), picked[3].clone()]);

        h.app.start("select.every_nth");
        h.frames(2);
        let one = json!({"items": [{"type": "body", "name": "Block"}]});
        h.app.run("select.set", one).unwrap();
        h.frames(2);
        assert!(h.app.every_nth.is_none());
        assert_eq!(h.app.session.selection, [Sel::Body { name: "Block".into() }]);
        // One item is nothing to thin out.
        h.app.start("select.every_nth");
        assert!(h.app.every_nth.is_none());
        assert_eq!(h.app.session.undo.len(), undo, "selecting is no undo step");
    }

    /// #18111: started again while it is open, in another tab, or on every body at once, Cancel and
    /// Esc bring back what was selected and nothing else. OK keeps what was typed just before it.
    #[test]
    fn the_window_always_brings_back_its_own_picks() {
        let mut h = Harness::new();
        h.app.run("solid.box", json!({"corner": [0, 0, 0], "length": 20, "width": 10, "height": 5, "body_name": "Block"})).unwrap();
        let picked = sides(&mut h);
        // Esc with no field focused: the window takes it before the view lets go of the selection.
        h.app.start("select.every_nth");
        h.frames(3);
        assert_eq!(h.app.session.selection.len(), 2);
        h.step(&json!({"key": "Escape"})).unwrap();
        h.frames(2);
        assert!(h.app.every_nth.is_none());
        assert_eq!(h.app.session.selection, picked);

        // A second start begins again from the same picks.
        h.app.start("select.every_nth");
        h.frames(3);
        h.app.start("select.every_nth");
        h.frames(3);
        assert!(h.widget("2 of 4 stay selected.").is_some());
        h.step(&json!({"click": {"handle": "dialog:cancel"}})).unwrap();
        h.frames(2);
        assert_eq!(h.app.session.selection, picked);

        // A value changed and OK pressed in one frame.
        h.app.start("select.every_nth");
        h.frames(3);
        h.step(&json!({"click": {"handle": "dialog:Every"}})).unwrap();
        let press = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        h.frame_with(vec![press(egui::Key::ArrowUp), press(egui::Key::Enter)]);
        h.frames(3);
        assert!(h.app.every_nth.is_none());
        assert_eq!(h.app.session.selection, [picked[0].clone(), picked[3].clone()], "every third");

        // Another tab: the picks are back in the first, and the second is left alone.
        h.app.session.execute("select.set", &json!({ "items": picked })).unwrap();
        h.app.start("select.every_nth");
        h.frames(3);
        crate::documents::new_tab(&mut h.app);
        h.frames(3);
        assert!(h.app.every_nth.is_none());
        assert!(!h.app.session.has_selection());
        crate::documents::switch(&mut h.app, 0);
        h.frames(3);
        assert_eq!(h.app.session.selection, picked);

        // Every body at once stays that one scope, however many there are.
        for (name, x) in [("B", 50), ("C", 60)] {
            h.app
                .run("solid.box", json!({"corner": [x, 0, 0], "length": 5, "width": 5, "height": 5, "operation": "new", "body_name": name}))
                .unwrap();
        }
        h.app.session.clear_selection();
        h.app.session.selection_all_bodies = true;
        h.app.start("select.every_nth");
        h.frames(3);
        assert!(h.widget("2 of 3 stay selected.").is_some());
        assert_eq!(h.app.session.selection, ["Block", "C"].map(|name| Sel::Body { name: name.into() }));
        h.step(&json!({"click": {"handle": "dialog:cancel"}})).unwrap();
        h.frames(2);
        assert!(h.app.session.all_bodies_selected());
    }
}
