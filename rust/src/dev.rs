//! Tuning config + dev menu.
//!
//! Every node in the `tunable` group exposes its exported properties (numbers, bools,
//! vectors, colours) under a section named after its class (or its `tuning_section`
//! meta). Values live in `res://config/tuning.cfg`:
//! - on start, any setting missing from the file is written with its code default,
//! - editing the file while the game runs applies it within half a second,
//! - F1 opens a menu with a slider per setting (pauses the game); Save writes the file.

use std::collections::{BTreeMap, HashMap, HashSet};

use godot::classes::control::{LayoutPreset, SizeFlags};
use godot::classes::input::MouseMode;
use godot::classes::{
    Button, CanvasLayer, CheckBox, ClassDb, ColorPickerButton, ConfigFile, Control, DirAccess,
    FileAccess, HBoxContainer, HSlider, INode, Input, InputEvent, InputEventKey, Label, LineEdit,
    Os, PanelContainer, ProjectSettings, ScrollContainer, SpinBox, StyleBoxFlat, TabContainer, VBoxContainer,
};
use godot::global::{Key, PropertyHint, PropertyUsageFlags};
use godot::prelude::*;

pub const GROUP: &str = "tunable";
/// Meta on a tunable node: section name to use instead of the class name.
pub const SECTION_META: &str = "tuning_section";
/// Meta on a tunable node: PackedStringArray of exported properties to leave alone
/// (per-instance layout like a door's width).
pub const SKIP_META: &str = "tuning_skip";

const RES_PATH: &str = "res://config/tuning.cfg";
const USER_PATH: &str = "user://tuning.cfg";

/// Make a node tunable: call from its `ready`.
pub fn register(node: &mut Gd<Node>, section: Option<&str>, skip: &[&str]) {
    node.add_to_group(GROUP);
    if let Some(s) = section {
        node.set_meta(SECTION_META, &s.to_variant());
    }
    if !skip.is_empty() {
        let arr: PackedStringArray = skip.iter().map(|s| GString::from(*s)).collect();
        node.set_meta(SKIP_META, &arr.to_variant());
    }
}

#[derive(Clone)]
struct Prop {
    name: String,
    ty: VariantType,
    /// Slider range (min, max, step) if the property declares one.
    range: Option<(f64, f64, f64)>,
}

struct Section {
    props: Vec<Prop>,
    defaults: HashMap<String, Variant>,
    values: HashMap<String, Variant>,
}

#[derive(GodotClass)]
#[class(base=Node)]
pub struct DevTools {
    base: Base<Node>,
    path: String,
    mtime: u64,
    seen: HashSet<i64>,
    sections: BTreeMap<String, Section>,
    /// Values from the file, applied to nodes as they appear.
    file: HashMap<String, HashMap<String, Variant>>,
    file_keys: HashSet<(String, String)>,
    poll: f32,
    write_missing: bool,
    menu: Option<Gd<CanvasLayer>>,
    menu_built_for: usize,
    rows: Vec<(String, Gd<Control>)>,
    status: Option<Gd<Label>>,
    dirty: bool,
    was_captured: bool,
}

#[godot_api]
impl INode for DevTools {
    fn init(base: Base<Node>) -> Self {
        let path = if Os::singleton().has_feature("editor") { RES_PATH } else { USER_PATH };
        Self {
            base,
            path: path.to_string(),
            mtime: 0,
            seen: HashSet::new(),
            sections: BTreeMap::new(),
            file: HashMap::new(),
            file_keys: HashSet::new(),
            poll: 0.0,
            write_missing: false,
            menu: None,
            menu_built_for: 0,
            rows: Vec::new(),
            status: None,
            dirty: false,
            was_captured: false,
        }
    }

    fn ready(&mut self) {
        self.base_mut().set_process_mode(godot::classes::node::ProcessMode::ALWAYS);
        self.load_file();
    }

    fn process(&mut self, delta: f64) {
        self.scan();
        if self.write_missing {
            self.write_missing = false;
            self.save_file();
        }
        self.poll -= delta as f32;
        if self.poll <= 0.0 {
            self.poll = 0.5;
            let m = FileAccess::get_modified_time(&self.path);
            if m != 0 && m != self.mtime {
                self.load_file();
                self.apply_all();
                self.refresh_menu();
                self.set_status("reloaded from file");
            }
        }
    }

    fn input(&mut self, event: Gd<InputEvent>) {
        if let Ok(key) = event.try_cast::<InputEventKey>() {
            if key.is_pressed() && !key.is_echo() && key.get_keycode() == Key::F1 {
                self.toggle_menu();
                if let Some(mut vp) = self.base().get_viewport() {
                    vp.set_input_as_handled();
                }
            }
        }
    }
}

#[godot_api]
impl DevTools {
    #[func]
    fn toggle_menu(&mut self) {
        let open = self.menu.as_ref().map(|m| m.is_visible()).unwrap_or(false);
        let mut input = Input::singleton();
        if open {
            if let Some(m) = self.menu.as_mut() {
                m.hide();
            }
            if self.was_captured {
                input.set_mouse_mode(MouseMode::CAPTURED);
            }
            self.set_paused(false);
        } else {
            if self.menu.is_none() || self.menu_built_for != self.sections.len() {
                self.build_menu();
            }
            self.refresh_menu();
            if let Some(m) = self.menu.as_mut() {
                m.show();
            }
            self.was_captured = input.get_mouse_mode() == MouseMode::CAPTURED;
            input.set_mouse_mode(MouseMode::VISIBLE);
            self.set_paused(true);
        }
    }

    /// Debug / tests: set one value as if from the menu.
    #[func]
    fn set_tuning(&mut self, section: GString, prop: GString, value: Variant) {
        self.edit(&section.to_string(), &prop.to_string(), value);
    }

    #[func]
    fn save(&mut self) {
        self.save_file();
        self.dirty = false;
        let p = self.path.clone();
        self.set_status(&format!("saved {p}"));
    }
}

impl DevTools {
    fn set_paused(&mut self, paused: bool) {
        if let Some(mut tree) = self.base().get_tree() {
            tree.set_pause(paused);
        }
    }

    fn set_status(&mut self, text: &str) {
        if let Some(l) = self.status.as_mut() {
            l.set_text(text);
        }
    }

    // ── nodes ───────────────────────────────────────────────────────

    fn tunables(&self) -> Vec<(String, Gd<Node>)> {
        let Some(mut tree) = self.base().get_tree() else {
            return Vec::new();
        };
        tree.get_nodes_in_group(GROUP)
            .iter_shared()
            .map(|n| (section_of(&n), n))
            .collect()
    }

    /// Picks up new tunable nodes: learns their section, then applies the file.
    fn scan(&mut self) {
        for (sec, mut node) in self.tunables() {
            let id = node.instance_id().to_i64();
            if !self.seen.insert(id) {
                continue;
            }
            if !self.sections.contains_key(&sec) {
                let props = tunable_props(&node);
                let mut defaults = HashMap::new();
                for p in &props {
                    defaults.insert(p.name.clone(), node.get(p.name.as_str()));
                }
                for p in &props {
                    if !self.file_keys.contains(&(sec.clone(), p.name.clone())) {
                        self.write_missing = true;
                    }
                }
                self.sections.insert(
                    sec.clone(),
                    Section { props, values: defaults.clone(), defaults },
                );
                // file overrides become the section's live values
                if let Some(over) = self.file.get(&sec).cloned() {
                    let s = self.sections.get_mut(&sec).unwrap();
                    for (k, v) in over {
                        if s.values.contains_key(&k) {
                            s.values.insert(k, v);
                        }
                    }
                }
            }
            if let Some(s) = self.sections.get(&sec) {
                let skip = skip_of(&node);
                for (k, v) in &s.values {
                    if !skip.contains(k) {
                        node.set(k.as_str(), v);
                    }
                }
            }
        }
    }

    fn apply_all(&mut self) {
        for (sec, over) in self.file.clone() {
            if let Some(s) = self.sections.get_mut(&sec) {
                for (k, v) in over {
                    if s.values.contains_key(&k) {
                        s.values.insert(k, v);
                    }
                }
            }
        }
        for (sec, mut node) in self.tunables() {
            if let Some(s) = self.sections.get(&sec) {
                let skip = skip_of(&node);
                for (k, v) in &s.values {
                    if !skip.contains(k) {
                        node.set(k.as_str(), v);
                    }
                }
            }
        }
    }

    fn edit(&mut self, sec: &str, prop: &str, value: Variant) {
        if let Some(s) = self.sections.get_mut(sec) {
            s.values.insert(prop.to_string(), value.clone());
        }
        for (s, mut node) in self.tunables() {
            if s == sec && !skip_of(&node).contains(prop) {
                node.set(prop, &value);
            }
        }
        self.dirty = true;
        self.set_status("unsaved changes");
    }

    // ── file ────────────────────────────────────────────────────────

    fn load_file(&mut self) {
        self.mtime = FileAccess::get_modified_time(&self.path);
        self.file.clear();
        self.file_keys.clear();
        let mut cfg = ConfigFile::new_gd();
        if cfg.load(&self.path) != godot::global::Error::OK {
            return;
        }
        for sec in cfg.get_sections().as_slice() {
            let mut map = HashMap::new();
            for key in cfg.get_section_keys(sec).as_slice() {
                let v = cfg.get_value(sec, key);
                self.file_keys.insert((sec.to_string(), key.to_string()));
                map.insert(key.to_string(), v);
            }
            self.file.insert(sec.to_string(), map);
        }
        // a section the file knows but whose node isn't loaded yet is applied on scan
    }

    fn save_file(&mut self) {
        let mut out = String::from(
            "; Tuning values. Edit while the game runs: changes apply within half a second.\n\
             ; F1 in game opens the dev menu; its Save rewrites this file (comments are not kept).\n\
             ; Settings missing from the file are added with their code defaults on start.\n",
        );
        // keep sections from the file whose nodes aren't in this level
        let mut all: BTreeMap<String, Vec<(String, Variant)>> = BTreeMap::new();
        for (sec, map) in &self.file {
            let mut v: Vec<_> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            all.insert(sec.clone(), v);
        }
        for (sec, s) in &self.sections {
            let v = s
                .props
                .iter()
                .map(|p| (p.name.clone(), s.values[&p.name].clone()))
                .collect();
            all.insert(sec.clone(), v);
        }
        for (sec, vals) in &all {
            out.push_str(&format!("\n[{sec}]\n"));
            for (k, v) in vals {
                out.push_str(&format!("{k} = {}\n", fmt_variant(v)));
            }
        }
        let dir = self.path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
        let abs = ProjectSettings::singleton().globalize_path(&dir);
        DirAccess::make_dir_recursive_absolute(&abs);
        if let Some(mut f) = FileAccess::open(&self.path, godot::classes::file_access::ModeFlags::WRITE) {
            f.store_string(&out);
            f.close();
        } else {
            godot_warn!("dev: could not write {}", self.path);
            return;
        }
        self.load_file();
    }

    // ── menu ────────────────────────────────────────────────────────

    fn build_menu(&mut self) {
        if let Some(mut old) = self.menu.take() {
            old.queue_free();
        }
        self.rows.clear();
        let me = self.to_gd();

        let mut layer = CanvasLayer::new_alloc();
        layer.set_layer(100);
        layer.set_name("DevMenu");

        let mut panel = PanelContainer::new_alloc();
        panel.set_anchors_preset(LayoutPreset::RIGHT_WIDE);
        panel.set_custom_minimum_size(Vector2::new(600.0, 0.0));
        panel.set_offset(godot::builtin::Side::LEFT, -600.0);
        let mut bg = StyleBoxFlat::new_gd();
        bg.set_bg_color(Color::from_rgba(0.04, 0.045, 0.06, 0.94));
        bg.set_content_margin_all(10.0);
        panel.add_theme_stylebox_override("panel", &bg);
        layer.add_child(&panel);

        let mut root = VBoxContainer::new_alloc();
        panel.add_child(&root);

        let mut title = Label::new_alloc();
        title.set_text("Dev menu (F1) — game paused");
        root.add_child(&title);

        let mut bar = HBoxContainer::new_alloc();
        root.add_child(&bar);
        let mut add_button = |text: &str, f: Box<dyn FnMut(&mut DevTools)>| {
            let mut b = Button::new_alloc();
            b.set_text(text);
            let dev = me.clone();
            let mut f = f;
            b.signals().pressed().connect(move || {
                let mut dev = dev.clone();
                f(&mut dev.bind_mut());
            });
            bar.add_child(&b);
        };
        add_button("Save", Box::new(|d| d.save()));
        add_button(
            "Reload file",
            Box::new(|d| {
                d.load_file();
                d.apply_all();
                d.refresh_menu();
                d.set_status("reloaded from file");
            }),
        );
        add_button(
            "Code defaults",
            Box::new(|d| {
                for s in d.sections.values_mut() {
                    s.values = s.defaults.clone();
                }
                let file = std::mem::take(&mut d.file);
                d.apply_all();
                d.file = file;
                d.refresh_menu();
                d.dirty = true;
                d.set_status("code defaults (not saved)");
            }),
        );
        add_button("Close", Box::new(|d| d.toggle_menu()));

        let mut filter = LineEdit::new_alloc();
        filter.set_placeholder("filter…");
        root.add_child(&filter);

        let mut status = Label::new_alloc();
        status.set_text(&format!("{}", self.path));
        root.add_child(&status);
        self.status = Some(status);

        let mut tabs = TabContainer::new_alloc();
        tabs.set_v_size_flags(SizeFlags::EXPAND_FILL);
        root.add_child(&tabs);

        for (sec, s) in &self.sections {
            let mut scroll = ScrollContainer::new_alloc();
            scroll.set_name(sec.as_str());
            scroll.set_horizontal_scroll_mode(godot::classes::scroll_container::ScrollMode::DISABLED);
            let mut list = VBoxContainer::new_alloc();
            list.set_h_size_flags(SizeFlags::EXPAND_FILL);
            scroll.add_child(&list);
            tabs.add_child(&scroll);
            for p in &s.props {
                let default = s.defaults[&p.name].clone();
                if let Some(row) = make_row(&me, sec, p, &default) {
                    list.add_child(&row);
                    self.rows.push((format!("{sec}/{}", p.name), row));
                }
            }
        }

        let rows: Vec<(String, Gd<Control>)> = self.rows.clone();
        filter.signals().text_changed().connect(move |text: GString| {
            let t = text.to_string().to_lowercase();
            for (name, row) in &rows {
                let mut row = row.clone();
                row.set_visible(t.is_empty() || name.to_lowercase().contains(&t));
            }
        });

        layer.hide();
        self.base_mut().add_child(&layer);
        self.menu = Some(layer);
        self.menu_built_for = self.sections.len();
    }

    /// Pushes current values into the widgets without firing their signals.
    fn refresh_menu(&mut self) {
        for (key, row) in &self.rows {
            let Some((sec, prop)) = key.split_once('/') else { continue };
            let Some(v) = self.sections.get(sec).and_then(|s| s.values.get(prop)) else {
                continue;
            };
            set_row_value(row, v);
        }
    }
}

fn section_of(node: &Gd<Node>) -> String {
    if node.has_meta(SECTION_META) {
        node.get_meta(SECTION_META).to_string()
    } else {
        node.get_class().to_string()
    }
}

fn skip_of(node: &Gd<Node>) -> HashSet<String> {
    if !node.has_meta(SKIP_META) {
        return HashSet::new();
    }
    node.get_meta(SKIP_META)
        .try_to::<PackedStringArray>()
        .map(|a| a.as_slice().iter().map(|s| s.to_string()).collect())
        .unwrap_or_default()
}

/// The class's own exported, editable properties of simple types.
fn tunable_props(node: &Gd<Node>) -> Vec<Prop> {
    let class = StringName::from(&node.get_class());
    let list = ClassDb::singleton()
        .class_get_property_list_ex(&class)
        .no_inheritance(true)
        .done();
    let skip = skip_of(node);
    let mut out = Vec::new();
    for d in list.iter_shared() {
        let name = d.get("name").map(|v| v.to_string()).unwrap_or_default();
        let usage = d.get("usage").and_then(|v| v.try_to::<i64>().ok()).unwrap_or(0);
        if usage & PropertyUsageFlags::EDITOR.ord() as i64 == 0 || skip.contains(&name) {
            continue;
        }
        let ty = d
            .get("type")
            .and_then(|v| v.try_to::<i64>().ok())
            .map(|t| VariantType::from_ord(t as i32))
            .unwrap_or(VariantType::NIL);
        if !matches!(
            ty,
            VariantType::FLOAT | VariantType::INT | VariantType::BOOL | VariantType::VECTOR2 | VariantType::VECTOR3 | VariantType::COLOR
        ) {
            continue;
        }
        let hint = d.get("hint").and_then(|v| v.try_to::<i64>().ok()).unwrap_or(0);
        let range = if hint == PropertyHint::RANGE.ord() as i64 {
            let hs = d.get("hint_string").map(|v| v.to_string()).unwrap_or_default();
            let parts: Vec<f64> = hs.split(',').filter_map(|s| s.trim().parse().ok()).collect();
            match parts.as_slice() {
                [a, b, step, ..] => Some((*a, *b, *step)),
                [a, b] => Some((*a, *b, 0.0)),
                _ => None,
            }
        } else {
            None
        };
        out.push(Prop { name, ty, range });
    }
    out
}

/// Number from an int or float variant.
fn num(v: &Variant) -> f64 {
    v.try_to::<f64>()
        .or_else(|_| v.try_to::<i64>().map(|i| i as f64))
        .unwrap_or(0.0)
}

fn fmt_f(x: f64) -> String {
    let s = format!("{:.4}", x);
    let s = s.trim_end_matches('0');
    let s = if s.ends_with('.') { format!("{s}0") } else { s.to_string() };
    if s == "-0.0" { "0.0".into() } else { s }
}

fn fmt_variant(v: &Variant) -> String {
    match v.get_type() {
        VariantType::FLOAT => fmt_f(v.to::<f64>()),
        VariantType::VECTOR2 => {
            let a = v.to::<Vector2>();
            format!("Vector2({}, {})", fmt_f(a.x as f64), fmt_f(a.y as f64))
        }
        VariantType::VECTOR3 => {
            let a = v.to::<Vector3>();
            format!("Vector3({}, {}, {})", fmt_f(a.x as f64), fmt_f(a.y as f64), fmt_f(a.z as f64))
        }
        VariantType::COLOR => {
            let c = v.to::<Color>();
            format!(
                "Color({}, {}, {}, {})",
                fmt_f(c.r as f64),
                fmt_f(c.g as f64),
                fmt_f(c.b as f64),
                fmt_f(c.a as f64)
            )
        }
        _ => godot::global::var_to_str(v).to_string(),
    }
}

/// Slider span for a value without a declared range.
fn auto_range(d: f64, int: bool) -> (f64, f64, f64) {
    let (lo, hi) = if d > 0.0 {
        (0.0, (d * 3.0).max(1.0))
    } else if d < 0.0 {
        ((d * 3.0).min(-1.0), 0.0)
    } else {
        (-1.0, 1.0)
    };
    let step = if int { 1.0 } else { ((hi - lo) / 1000.0).min(0.001).max(0.0001) };
    (lo, hi, step)
}

fn label(text: &str) -> Gd<Label> {
    let mut l = Label::new_alloc();
    l.set_text(text);
    l.set_custom_minimum_size(Vector2::new(230.0, 0.0));
    l.set_clip_text(true);
    l.set_tooltip_text(text);
    l.set_mouse_filter(godot::classes::control::MouseFilter::PASS);
    l
}

fn spin(lo: f64, hi: f64, step: f64, v: f64) -> Gd<SpinBox> {
    let mut s = SpinBox::new_alloc();
    s.set_min(lo);
    s.set_max(hi);
    s.set_step(step);
    s.set_allow_greater(true);
    s.set_allow_lesser(true);
    s.set_value_no_signal(v);
    s.set_custom_minimum_size(Vector2::new(96.0, 0.0));
    s
}

fn make_row(dev: &Gd<DevTools>, sec: &str, p: &Prop, default: &Variant) -> Option<Gd<Control>> {
    let mut row = HBoxContainer::new_alloc();
    row.add_child(&label(&p.name));
    let (sec, name) = (sec.to_string(), p.name.clone());
    match p.ty {
        VariantType::FLOAT | VariantType::INT => {
            let int = p.ty == VariantType::INT;
            let d = num(default);
            let (lo, hi, step) = p.range.unwrap_or_else(|| auto_range(d, int));
            let step = if step > 0.0 { step } else if int { 1.0 } else { 0.001 };
            let mut slider = HSlider::new_alloc();
            slider.set_min(lo);
            slider.set_max(hi);
            slider.set_step(step);
            slider.set_allow_greater(true);
            slider.set_allow_lesser(true);
            slider.set_h_size_flags(SizeFlags::EXPAND_FILL);
            slider.set_v_size_flags(SizeFlags::SHRINK_CENTER);
            let mut sb = spin(lo, hi, step, d);
            // one shared value: dragging the slider updates the box and vice versa
            sb.share(&slider);
            let dev = dev.clone();
            slider.signals().value_changed().connect(move |v: f64| {
                let value = if int { (v.round() as i64).to_variant() } else { v.to_variant() };
                dev.clone().bind_mut().edit(&sec, &name, value);
            });
            row.add_child(&slider);
            row.add_child(&sb);
        }
        VariantType::BOOL => {
            let mut cb = CheckBox::new_alloc();
            cb.set_pressed_no_signal(default.try_to::<bool>().unwrap_or(false));
            let dev = dev.clone();
            cb.signals().toggled().connect(move |on: bool| {
                dev.clone().bind_mut().edit(&sec, &name, on.to_variant());
            });
            row.add_child(&cb);
        }
        VariantType::COLOR => {
            let mut cp = ColorPickerButton::new_alloc();
            cp.set_pick_color(default.try_to::<Color>().unwrap_or(Color::WHITE));
            cp.set_custom_minimum_size(Vector2::new(120.0, 24.0));
            cp.set_h_size_flags(SizeFlags::EXPAND_FILL);
            let dev = dev.clone();
            cp.signals().color_changed().connect(move |c: Color| {
                dev.clone().bind_mut().edit(&sec, &name, c.to_variant());
            });
            row.add_child(&cp);
        }
        VariantType::VECTOR2 | VariantType::VECTOR3 => {
            let three = p.ty == VariantType::VECTOR3;
            let comps: Vec<f32> = if three {
                let v = default.try_to::<Vector3>().unwrap_or(Vector3::ZERO);
                vec![v.x, v.y, v.z]
            } else {
                let v = default.try_to::<Vector2>().unwrap_or(Vector2::ZERO);
                vec![v.x, v.y]
            };
            let boxes: Vec<Gd<SpinBox>> = comps
                .iter()
                .map(|c| {
                    let mut s = spin(-1000.0, 1000.0, 0.001, *c as f64);
                    s.set_h_size_flags(SizeFlags::EXPAND_FILL);
                    s
                })
                .collect();
            for b in &boxes {
                let all = boxes.clone();
                let dev = dev.clone();
                let (sec, name) = (sec.clone(), name.clone());
                b.clone().signals().value_changed().connect(move |_v: f64| {
                    let c: Vec<f32> = all.iter().map(|s| s.get_value() as f32).collect();
                    let value = if c.len() == 3 {
                        Vector3::new(c[0], c[1], c[2]).to_variant()
                    } else {
                        Vector2::new(c[0], c[1]).to_variant()
                    };
                    dev.clone().bind_mut().edit(&sec, &name, value);
                });
                row.add_child(b);
            }
        }
        _ => return None,
    }
    Some(row.upcast())
}

/// Sets a row's widgets to `v` without emitting their change signals.
fn set_row_value(row: &Gd<Control>, v: &Variant) {
    let kids: Vec<Gd<Node>> = row.get_children().iter_shared().collect();
    match v.get_type() {
        VariantType::FLOAT | VariantType::INT => {
            let x = num(v);
            for k in kids {
                if let Ok(mut s) = k.try_cast::<HSlider>() {
                    s.set_value_no_signal(x);
                }
            }
            // the shared SpinBox reads the same value but needs a redraw nudge
            for k in row.get_children().iter_shared() {
                if let Ok(mut s) = k.try_cast::<SpinBox>() {
                    s.set_value_no_signal(x);
                }
            }
        }
        VariantType::BOOL => {
            for k in kids {
                if let Ok(mut c) = k.try_cast::<CheckBox>() {
                    c.set_pressed_no_signal(v.try_to::<bool>().unwrap_or(false));
                }
            }
        }
        VariantType::COLOR => {
            for k in kids {
                if let Ok(mut c) = k.try_cast::<ColorPickerButton>() {
                    c.set_pick_color(v.try_to::<Color>().unwrap_or(Color::WHITE));
                }
            }
        }
        VariantType::VECTOR2 | VariantType::VECTOR3 => {
            let comps: Vec<f32> = if let Ok(a) = v.try_to::<Vector3>() {
                vec![a.x, a.y, a.z]
            } else if let Ok(a) = v.try_to::<Vector2>() {
                vec![a.x, a.y]
            } else {
                vec![]
            };
            let mut i = 0;
            for k in kids {
                if let Ok(mut s) = k.try_cast::<SpinBox>() {
                    if let Some(c) = comps.get(i) {
                        s.set_value_no_signal(*c as f64);
                    }
                    i += 1;
                }
            }
        }
        _ => {}
    }
}
