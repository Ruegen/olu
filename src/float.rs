//! Floating Hyprland windows for assets on the Olu desktop.
//! Images, charts, and other pieces are real windows. They are not drawn onto the talk canvas.

use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

const TITLE_PREFIX: &str = "olu-asset-";
const PAD_LEFT: i32 = 32;
const PAD_TOP: i32 = 32;
const PAD_RIGHT: i32 = 68;
const PAD_BOTTOM: i32 = 60;

struct AssetWin {
    spec: std::path::PathBuf,
    child: Child,
    address: String,
    photo: bool,
    rect: (i32, i32, i32, i32),
}

struct Stage {
    windows: Vec<AssetWin>,
    photo_index: usize,
}

static STAGE: Mutex<Option<Stage>> = Mutex::new(None);

pub fn talk_workspace() -> i64 {
    if let Some(id) = crate::workspace::held() {
        return id;
    }
    match crate::workspace::last_workspace() {
        Ok(id) => {
            crate::workspace::remember(id);
            id
        }
        Err(_) => 0,
    }
}

pub fn clear() {
    fade_out();
    close_all();
}

pub fn close_address(address: &str) {
    if address.is_empty() {
        return;
    }
    let _ = with_window(
        address,
        "hl.dispatch(hl.dsp.window.close({ window = w }));",
    );
    let mut guard = STAGE.lock().expect("assets");
    if let Some(stage) = guard.as_mut() {
        stage.windows.retain(|window| window.address != address);
    }
}

pub fn fade_out() {
    let windows: Vec<(String, std::path::PathBuf)> = {
        let guard = STAGE.lock().expect("assets");
        let Some(stage) = guard.as_ref() else {
            return;
        };
        stage
            .windows
            .iter()
            .map(|window| (window.address.clone(), window.spec.clone()))
            .collect()
    };
    for (address, spec) in windows {
        let _ = patch_spec(&spec, json!({"fade": "out"}));
        fade_address(&address, true);
    }
}

pub fn close_all() {
    let mut guard = STAGE.lock().expect("assets");
    let Some(mut stage) = guard.take() else {
        return;
    };
    for mut window in stage.windows.drain(..) {
        if !window.address.is_empty() {
            let _ = with_window(
                &window.address,
                "hl.dispatch(hl.dsp.window.close({ window = w }));",
            );
        }
        let _ = window.child.kill();
        let _ = window.child.wait();
        let _ = std::fs::remove_file(&window.spec);
    }
    let _ = std::fs::remove_dir_all(asset_dir());
}

fn abandon(mut windows: Vec<AssetWin>) {
    for window in windows.drain(..) {
        if !window.address.is_empty() {
            close_address(&window.address);
        }
        let mut child = window.child;
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn desktop_live() -> bool {
    crate::paths::runtime_dir().join("desktop-live").exists()
}

pub fn show_scene(items: &[crate::browse::SceneItem]) -> Result<()> {
    if !desktop_live() {
        return Ok(());
    }
    clear();
    let theme = crate::theme::Theme::load();
    let mut windows = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let photo = !item.image.is_empty();
        let spec = json!({
            "title": format!("{TITLE_PREFIX}{index}"),
            "kind": item.kind,
            "text": item.text,
            "image": item.image,
            "shape": item.shape,
            "media": item.media,
            "motion": item.motion,
            "image_side": item.image_side,
            "foreground": theme.foreground,
            "accent": theme.accent,
            "font": theme.font,
            "background": theme.background,
            "panel": theme.panel,
            "fade": "in"
        });
        let rect = content_rect(item.x, item.y, item.width, item.height, item.media || photo);
        let mut spec = spec;
        spec["width"] = json!(rect.2);
        spec["height"] = json!(rect.3);
        match spawn_qml(index, spec, rect, photo) {
            Ok(window) => windows.push(window),
            Err(err) => {
                abandon(windows);
                return Err(err);
            }
        }
    }
    let mut order: Vec<(i32, String)> = items
        .iter()
        .zip(windows.iter())
        .map(|(item, window)| (item.z, window.address.clone()))
        .collect();
    store(windows, 0);
    raise_all();
    order.sort_by_key(|(z, _)| *z);
    for (_, address) in order {
        raise(&address);
    }
    keep_olu_focus();
    Ok(())
}

pub fn show_articles(cards: &[crate::browse::Article]) -> Result<()> {
    if !desktop_live() {
        return Ok(());
    }
    clear();
    let theme = crate::theme::Theme::load();
    let mut windows = Vec::new();
    for (index, card) in cards.iter().enumerate() {
        let spec = json!({
            "title": format!("{TITLE_PREFIX}{index}"),
            "kind": "article",
            "text": card.text,
            "image": card.image,
            "image_side": card.image_side,
            "media": !card.image.is_empty(),
            "foreground": theme.foreground,
            "accent": theme.accent,
            "font": theme.font,
            "background": theme.background,
            "panel": theme.panel,
            "fade": "in"
        });
        let height = if card.height > 0.04 { card.height } else { 0.28 };
        let rect = content_rect(card.x, card.y, card.width, height, !card.image.is_empty());
        let mut spec = spec;
        spec["width"] = json!(rect.2);
        spec["height"] = json!(rect.3);
        match spawn_qml(index, spec, rect, false) {
            Ok(window) => windows.push(window),
            Err(err) => {
                abandon(windows);
                return Err(err);
            }
        }
    }
    store(windows, 0);
    raise_all();
    keep_olu_focus();
    Ok(())
}

pub fn show_shadow_plate(x: i32, y: i32, w: i32, h: i32) -> Result<String> {
    let spec = json!({
        "title": format!("{TITLE_PREFIX}shadow"),
        "kind": "shadow",
        "media": true,
        "fade": "in"
    });
    let rect = (
        x - PAD_LEFT,
        y - PAD_TOP,
        w + PAD_LEFT + PAD_RIGHT,
        h + PAD_TOP + PAD_BOTTOM,
    );
    let mut spec = spec;
    spec["width"] = json!(rect.2);
    spec["height"] = json!(rect.3);
    let window = spawn_qml(900, spec, rect, false)?;
    let address = window.address.clone();
    let mut guard = STAGE.lock().expect("assets");
    match guard.as_mut() {
        Some(stage) => stage.windows.push(window),
        None => {
            *guard = Some(Stage {
                windows: vec![window],
                photo_index: 0,
            });
        }
    }
    Ok(address)
}

pub fn next_photo() -> Result<()> {
    let mut guard = STAGE.lock().expect("assets");
    let Some(stage) = guard.as_mut() else {
        anyhow::bail!("no photos");
    };
    let photos: Vec<usize> = stage
        .windows
        .iter()
        .enumerate()
        .filter(|(_, window)| window.photo)
        .map(|(index, _)| index)
        .collect();
    if photos.is_empty() {
        anyhow::bail!("no photos");
    }
    stage.photo_index = (stage.photo_index + 1) % photos.len();
    let front = photos[stage.photo_index];
    let address = stage.windows[front].address.clone();
    drop(guard);
    raise(&address);
    Ok(())
}

pub fn fullscreen() -> Result<()> {
    let screen = crate::grid::current_screen();
    let (ox, oy) = monitor_origin();
    let guard = STAGE.lock().expect("assets");
    let Some(stage) = guard.as_ref() else {
        anyhow::bail!("nothing to show");
    };
    let front = stage
        .windows
        .iter()
        .filter(|window| window.photo)
        .nth(stage.photo_index)
        .or_else(|| stage.windows.last());
    let Some(window) = front else {
        anyhow::bail!("nothing to show");
    };
    let address = window.address.clone();
    drop(guard);
    place(&address, ox, oy, screen.logical_w, screen.logical_h)?;
    raise(&address);
    raise_omi();
    Ok(())
}

pub fn resize_front(width: f32, height: f32) -> Result<()> {
    let guard = STAGE.lock().expect("assets");
    let Some(stage) = guard.as_ref() else {
        anyhow::bail!("nothing to resize");
    };
    let Some(window) = stage.windows.last() else {
        anyhow::bail!("nothing to resize");
    };
    let address = window.address.clone();
    drop(guard);
    let screen = crate::grid::current_screen();
    let (ox, oy) = monitor_origin();
    let w = ((width * screen.logical_w as f32).round() as i32).max(80);
    let h = ((height * screen.logical_h as f32).round() as i32).max(80);
    place(&address, ox + 80, oy + 80, w, h)
}

fn store(windows: Vec<AssetWin>, photo_index: usize) {
    *STAGE.lock().expect("assets") = Some(Stage {
        windows,
        photo_index,
    });
}

fn raise_photo(index: usize) {
    let guard = STAGE.lock().expect("assets");
    let Some(stage) = guard.as_ref() else {
        return;
    };
    if let Some(window) = stage.windows.get(index) {
        raise(&window.address);
    }
}

fn spawn_qml(index: usize, spec: Value, rect: (i32, i32, i32, i32), photo: bool) -> Result<AssetWin> {
    let dir = asset_dir();
    std::fs::create_dir_all(&dir)?;
    let id = format!("{index}");
    let title = spec["title"]
        .as_str()
        .unwrap_or("olu-asset")
        .to_string();
    let spec_path = dir.join(format!("{id}.json"));
    std::fs::write(&spec_path, spec.to_string())?;
    crate::watch::bump_asset();
    let root = crate::paths::repo_root();
    crate::hypr::forget(&title);
    let child = Command::new("qml6")
        .arg(root.join("qml/Asset.qml"))
        .arg("--")
        .arg(spec_path.display().to_string())
        .arg(crate::paths::runtime_dir())
        .env("QML_XHR_ALLOW_FILE_READ", "1")
        .env("OLU_ROOT", root.display().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("start asset window")?;
    let mut child = child;
    let opened = match crate::hypr::wait_for_title(&title, Duration::from_secs(6)) {
        Ok(opened) => opened,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
    };
    let address = opened.address;
    if let Err(err) = dress(&address).and_then(|_| place(&address, rect.0, rect.1, rect.2, rect.3)) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }
    fade_spec(&address, &spec_path, false);
    keep_olu_focus();
    Ok(AssetWin {
        spec: spec_path,
        child,
        address,
        photo,
        rect,
    })
}

pub fn wait_for_pid(_pid: u32, title_part: &str) -> Result<String> {
    Ok(crate::hypr::wait_for_title(title_part, Duration::from_secs(6))?.address)
}

pub fn install_rules() {
    // Hyprland matches these with a regular expression. A Lua escape such as
    // `%-` does not match the hyphen in `olu-asset`, so the rule never applied.
    // Overlay windows must not take focus. Otherwise each photo steals the
    // talk desktop and Olu looks like it closed.
    let _ = eval(
        "hl.window_rule({ name = \"olu-asset-bare\", match = { title = \".*olu-asset.*\" }, float = true, pin = false, border_size = 0, rounding = 0, no_focus = true, no_initial_focus = true, [\"hyprbars:no_bar\"] = true, tag = \"-omarchy-titlebar\" })",
    );
    let _ = eval(
        "hl.window_rule({ name = \"olu-asset-class\", match = { class = \"^olu-asset$\" }, float = true, pin = false, border_size = 0, rounding = 0, no_focus = true, no_initial_focus = true, [\"hyprbars:no_bar\"] = true, tag = \"-omarchy-titlebar\" })",
    );
    let _ = eval(
        "hl.window_rule({ name = \"olu-asset-qml\", match = { class = \"org.qt-project.qml\", title = \".*olu-asset.*\" }, float = true, pin = false, border_size = 0, rounding = 0, no_focus = true, no_initial_focus = true, [\"hyprbars:no_bar\"] = true, tag = \"-omarchy-titlebar\" })",
    );
    // Active and inactive desktop opacity must not wash Olu out. The override
    // keeps each Olu window at 100% while it is not fading. set_prop cannot
    // turn that override on, so a fade turns the asset rule off and back on.
    let _ = eval(
        "olu_asset_opacity = hl.window_rule({ name = \"olu-asset-opaque\", match = { title = \".*olu-asset.*\" }, opacity = \"1.0 override 1.0 override\" })",
    );
    let _ = eval(
        "olu_asset_class_opacity = hl.window_rule({ name = \"olu-asset-class-opaque\", match = { class = \"^olu-asset$\" }, opacity = \"1.0 override 1.0 override\" })",
    );
    let _ = eval(
        "olu_talk_opacity = hl.window_rule({ name = \"olu-talk-opaque\", match = { title = \"^Olu$\" }, opacity = \"1.0 override 1.0 override\" })",
    );
    // A pin shows the window on every workspace. An earlier rule pinned Omi,
    // and Hyprland keeps that rule until it is turned off by name.
    let _ = eval("hl.window_rule({ name = \"olu-omi\", enabled = false })");
    let _ = eval(
        "hl.window_rule({ name = \"olu-omi\", match = { title = \"^olu-omi$\" }, float = true, pin = false, border_size = 0, rounding = 0, no_focus = true, no_initial_focus = true, [\"hyprbars:no_bar\"] = true, tag = \"-omarchy-titlebar\" })",
    );
    let _ = eval(
        "olu_omi_opacity = hl.window_rule({ name = \"olu-omi-opaque\", match = { title = \"^olu-omi$\" }, opacity = \"1.0 override 1.0 override\" })",
    );
    set_opacity_lock(true);
    let workspace = talk_workspace();
    if workspace > 0 {
        set_workspace_rules(workspace);
    }
}

fn set_workspace_rules(workspace: i64) {
    let _ = eval(
        "hl.window_rule({ name = \"olu-talk-workspace\", enabled = false }); \
         hl.window_rule({ name = \"olu-omi-workspace\", enabled = false }); \
         hl.window_rule({ name = \"olu-asset-workspace\", enabled = false }); \
         hl.window_rule({ name = \"olu-talk-initial\", enabled = false }); \
         hl.window_rule({ name = \"olu-omi-initial\", enabled = false }); \
         hl.window_rule({ name = \"olu-asset-initial\", enabled = false })",
    );
    let _ = eval(&format!(
        "hl.window_rule({{ name = \"olu-talk-workspace\", match = {{ title = \"^Olu$\" }}, workspace = \"{workspace} silent\" }})"
    ));
    let _ = eval(&format!(
        "hl.window_rule({{ name = \"olu-omi-workspace\", match = {{ title = \"^olu-omi$\" }}, workspace = \"{workspace} silent\" }})"
    ));
    let _ = eval(&format!(
        "hl.window_rule({{ name = \"olu-asset-workspace\", match = {{ title = \".*olu-asset.*\" }}, workspace = \"{workspace} silent\" }})"
    ));
    // Qt can map a window with the title still empty. The first title is already set at that point.
    let _ = eval(&format!(
        "hl.window_rule({{ name = \"olu-talk-initial\", match = {{ initial_title = \"^Olu$\" }}, workspace = \"{workspace} silent\" }})"
    ));
    let _ = eval(&format!(
        "hl.window_rule({{ name = \"olu-omi-initial\", match = {{ initial_title = \"^olu-omi$\" }}, workspace = \"{workspace} silent\" }})"
    ));
    let _ = eval(&format!(
        "hl.window_rule({{ name = \"olu-asset-initial\", match = {{ initial_title = \".*olu-asset.*\" }}, workspace = \"{workspace} silent\" }})"
    ));
}

/// Keep Olu on the desktop after every other desktop on this monitor.
pub fn settle_last_workspace() {
    let Ok(last) = crate::workspace::last_workspace() else {
        return;
    };
    let previous = crate::workspace::held();
    crate::workspace::remember(last);
    if previous != Some(last) {
        set_workspace_rules(last);
        crate::watch::bump_state();
    }
    let Ok(clients) = hypr_clients() else {
        return;
    };
    for client in clients {
        let title = client["title"].as_str().unwrap_or("");
        if !crate::workspace::is_olu_title(title) {
            continue;
        }
        let address = client["address"].as_str().unwrap_or("");
        let workspace = client["workspace"]["id"].as_i64().unwrap_or(0);
        let pinned = client["pinned"].as_bool() == Some(true);
        if workspace != last || pinned {
            keep_on_last_workspace(address, title);
        }
    }
}

fn hypr_clients() -> Result<Vec<Value>> {
    let out = Command::new("hyprctl")
        .args(["clients", "-j"])
        .output()
        .context("hyprctl clients")?;
    let value: Value = serde_json::from_slice(&out.stdout)?;
    Ok(value.as_array().cloned().unwrap_or_default())
}

pub fn keep_on_last_workspace(address: &str, title: &str) {
    if !is_olu_window(title) {
        return;
    }
    let workspace = talk_workspace();
    if workspace <= 0 || address.is_empty() {
        return;
    }
    // The talk desktop stays fullscreen. Only Omi and the asset windows float,
    // and a pinned window is drawn on every workspace.
    let stay = if title == "Olu" {
        format!(
            "hl.dispatch(hl.dsp.window.move({{ workspace = \"{workspace}\", follow = false, window = w }}));"
        )
    } else {
        format!(
            "hl.dispatch(hl.dsp.window.float({{ action = \"enable\", window = w }})); \
             hl.dispatch(hl.dsp.window.pin({{ action = \"disable\", window = w }})); \
             hl.dispatch(hl.dsp.window.move({{ workspace = \"{workspace}\", follow = false, window = w }}));"
        )
    };
    let _ = with_window(address, &stay);
    raise_omi();
}

fn is_olu_window(title: &str) -> bool {
    title == "Olu" || title == "olu-omi" || title.contains("olu-asset")
}

fn set_opacity_lock(on: bool) {
    let flag = if on { "true" } else { "false" };
    let _ = eval(&format!(
        "if olu_asset_opacity then olu_asset_opacity:set_enabled({flag}) end; \
         if olu_asset_class_opacity then olu_asset_class_opacity:set_enabled({flag}) end; \
         if olu_talk_opacity then olu_talk_opacity:set_enabled(true) end"
    ));
}

fn keep_opaque(address: &str) {
    if address.is_empty() {
        return;
    }
    let _ = with_window(
        address,
        "hl.dispatch(hl.dsp.window.set_prop({ window = w, prop = \"opacity\", value = \"1\" }));",
    );
}

pub fn dress(address: &str) -> Result<()> {
    let workspace = talk_workspace();
    if workspace <= 0 {
        anyhow::bail!("Olu has no desktop to open on");
    }
    with_window(
        address,
        &format!(
            "hl.dispatch(hl.dsp.window.float({{ action = \"enable\", window = w }})); \
             hl.dispatch(hl.dsp.window.pin({{ action = \"disable\", window = w }})); \
             hl.dispatch(hl.dsp.window.move({{ workspace = \"{workspace}\", follow = false, window = w }})); \
             hl.dispatch(hl.dsp.window.tag({{ tag = \"-omarchy-titlebar\", window = w }})); \
             hl.dispatch(hl.dsp.window.tag({{ tag = \"-omarchy-titlebar*\", window = w }})); \
             hl.dispatch(hl.dsp.window.set_prop({{ window = w, prop = \"decorate\", value = \"0\" }})); \
             hl.dispatch(hl.dsp.window.set_prop({{ window = w, prop = \"border_size\", value = \"0\" }})); \
             hl.dispatch(hl.dsp.window.set_prop({{ window = w, prop = \"rounding\", value = \"0\" }})); \
             hl.dispatch(hl.dsp.window.set_prop({{ window = w, prop = \"opacity\", value = \"1\" }})); \
             hl.dispatch(hl.dsp.window.alter_zorder({{ mode = \"top\", window = w }}));"
        ),
    )?;
    Ok(())
}

pub fn place(address: &str, x: i32, y: i32, w: i32, h: i32) -> Result<()> {
    with_window(
        address,
        &format!(
            "hl.dispatch(hl.dsp.window.resize({{ x = {w}, y = {h}, relative = false, window = w }})); \
             hl.dispatch(hl.dsp.window.move({{ x = {x}, y = {y}, relative = false, window = w }}));"
        ),
    )
}

pub fn raise(address: &str) {
    let _ = with_window(
        address,
        "hl.dispatch(hl.dsp.window.alter_zorder({ mode = \"top\", window = w }));",
    );
}

pub fn raise_all() {
    keep_olu_fullscreen();
    let guard = STAGE.lock().expect("assets");
    let Some(stage) = guard.as_ref() else {
        return;
    };
    let placed: Vec<(String, (i32, i32, i32, i32))> = stage
        .windows
        .iter()
        .map(|window| (window.address.clone(), window.rect))
        .collect();
    drop(guard);
    for (address, rect) in placed {
        let _ = place(&address, rect.0, rect.1, rect.2, rect.3);
        raise(&address);
        let _ = with_window(
            &address,
            "hl.dispatch(hl.dsp.window.set_prop({ window = w, prop = \"decorate\", value = \"0\" })); \
             hl.dispatch(hl.dsp.window.set_prop({ window = w, prop = \"border_size\", value = \"0\" })); \
             hl.dispatch(hl.dsp.window.set_prop({ window = w, prop = \"rounding\", value = \"0\" })); \
             hl.dispatch(hl.dsp.window.set_prop({ window = w, prop = \"opacity\", value = \"1\" }));",
        );
    }
    set_opacity_lock(true);
    keep_olu_focus();
}

pub fn fade_address(address: &str, out: bool) {
    let spec = spec_for(address);
    fade_spec(address, spec.as_deref().unwrap_or(std::path::Path::new("")), out);
}

fn fade_spec(address: &str, spec: &std::path::Path, out: bool) {
    if address.is_empty() {
        return;
    }
    let spec = if spec.as_os_str().is_empty() {
        None
    } else {
        Some(spec.to_path_buf())
    };
    if let Some(spec) = spec.as_ref() {
        if out || !fade_done_path(spec).exists() {
            if out {
                let _ = std::fs::remove_file(fade_done_path(spec));
            }
            let _ = patch_spec(spec, json!({"fade": if out { "out" } else { "in" }}));
        }
    }
    // The opaque rule blocks opacity changes, so fade with the rule off.
    set_opacity_lock(false);
    let opacity = if out { "0" } else { "1" };
    if !out {
        let _ = with_window(
            address,
            "hl.dispatch(hl.dsp.window.set_prop({ window = w, prop = \"opacity\", value = \"0\" }));",
        );
    }
    let _ = with_window(
        address,
        &format!(
            "hl.dispatch(hl.dsp.window.set_prop({{ window = w, prop = \"opacity\", value = \"{opacity}\" }}));"
        ),
    );
    if let Some(spec) = spec.as_ref() {
        if out || !fade_done_path(spec).exists() {
            wait_for_fade(spec);
        }
    }
    if !out {
        keep_opaque(address);
    }
    set_opacity_lock(true);
    if !out {
        keep_opaque(address);
    }
}

fn spec_for(address: &str) -> Option<std::path::PathBuf> {
    let guard = STAGE.lock().expect("assets");
    let stage = guard.as_ref()?;
    stage
        .windows
        .iter()
        .find(|window| window.address == address)
        .map(|window| window.spec.clone())
}

fn fade_done_path(spec: &std::path::Path) -> std::path::PathBuf {
    spec.with_extension("fade")
}

pub fn fade_done_file(name: &str) -> std::path::PathBuf {
    asset_dir().join(format!("{name}.fade"))
}

fn wait_for_fade(spec: &std::path::Path) {
    let done = fade_done_path(spec);
    let dir = spec.parent().unwrap_or(spec);
    let title = spec
        .file_stem()
        .and_then(|stem| stem.to_str())
        .map(|stem| format!("{TITLE_PREFIX}{stem}"))
        .unwrap_or_default();
    while !done.exists() {
        if !title.is_empty() && !window_title_open(&title) {
            break;
        }
        let status = Command::new("inotifywait")
            .args([
                "-q",
                "-t",
                "2",
                "-e",
                "close_write,moved_to,create",
                dir.to_str().unwrap_or(""),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_err() {
            break;
        }
    }
}

fn window_title_open(title: &str) -> bool {
    let Ok(clients) = hypr_clients() else {
        return false;
    };
    clients
        .iter()
        .any(|client| client["title"].as_str() == Some(title))
}

pub fn on_window_open() {
    // A newly opened asset can cover Omi. Raise Omi once for that open, not on a timer.
    raise_omi();
}

fn keep_olu_fullscreen() {
    let here = crate::workspace::active_workspace().ok();
    let last = talk_workspace();
    if here != Some(last) {
        return;
    }
    let _ = eval(
        "local olu = hl.get_window(\"title:Olu\"); if olu then hl.dispatch(hl.dsp.window.fullscreen({ mode = \"fullscreen\", action = \"set\", window = olu })) end",
    );
}

pub fn keep_olu_focused() {
    keep_olu_fullscreen();
    // Focusing the talk window would switch the user off the desktop they are on.
    let here = crate::workspace::active_workspace().ok();
    let last = talk_workspace();
    if here == Some(last) {
        let _ = eval(
            "local olu = hl.get_window(\"title:Olu\"); if olu then hl.dispatch(hl.dsp.focus({ window = olu })) end",
        );
    }
    raise_omi();
}

pub fn clear_rules() {
    let _ = eval(
        "hl.window_rule({ name = \"olu-asset-bare\", enabled = false }); \
         hl.window_rule({ name = \"olu-asset-class\", enabled = false }); \
         hl.window_rule({ name = \"olu-asset-qml\", enabled = false }); \
         hl.window_rule({ name = \"olu-omi\", enabled = false }); \
         hl.window_rule({ name = \"olu-talk-workspace\", enabled = false }); \
         hl.window_rule({ name = \"olu-omi-workspace\", enabled = false }); \
         hl.window_rule({ name = \"olu-asset-workspace\", enabled = false }); \
         hl.window_rule({ name = \"olu-talk-initial\", enabled = false }); \
         hl.window_rule({ name = \"olu-omi-initial\", enabled = false }); \
         hl.window_rule({ name = \"olu-asset-initial\", enabled = false })",
    );
}

pub fn raise_omi() {
    let _ = eval(
        "local omi = hl.get_window(\"title:olu-omi\"); if omi then hl.dispatch(hl.dsp.window.pin({ action = \"disable\", window = omi })); hl.dispatch(hl.dsp.window.alter_zorder({ mode = \"top\", window = omi })) end",
    );
}

pub fn follow_omi() {
    let path = crate::paths::runtime_dir().join("omi-place.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let Ok(place) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    if place["visible"].as_bool() == Some(false) {
        return;
    }
    let (ox, oy) = monitor_origin();
    let bouncing = place["bouncing"].as_bool() == Some(true);
    let x = ox + place["x"].as_i64().unwrap_or(0) as i32;
    let y = oy + place["y"].as_i64().unwrap_or(0) as i32;
    let extra = if bouncing { 36 } else { 0 };
    let w = place["w"].as_i64().unwrap_or(108).max(40) as i32 + extra;
    let h = place["h"].as_i64().unwrap_or(108).max(40) as i32 + extra;
    let _ = eval(&format!(
        "local omi = hl.get_window(\"title:olu-omi\"); if omi then hl.dispatch(hl.dsp.window.resize({{ x = {w}, y = {h}, relative = false, window = omi }})); hl.dispatch(hl.dsp.window.move({{ x = {x}, y = {y}, relative = false, window = omi }})); hl.dispatch(hl.dsp.window.alter_zorder({{ mode = \"top\", window = omi }})); end"
    ));
}

pub fn start_omi() -> Result<Child> {
    let root = crate::paths::repo_root();
    crate::hypr::forget("olu-omi");
    let child = Command::new("qml6")
        .arg(root.join("qml/OmiWindow.qml"))
        .arg("--")
        .arg(crate::paths::runtime_dir())
        .env("QML_XHR_ALLOW_FILE_READ", "1")
        .env("OLU_ROOT", root.display().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("start Omi window")?;
    let mut child = child;
    let opened = match crate::hypr::wait_for_title("olu-omi", Duration::from_secs(6)) {
        Ok(opened) => opened,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
    };
    let address = opened.address;
    if let Err(err) = dress(&address) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(err);
    }
    follow_omi();
    raise_omi();
    keep_olu_focus();
    Ok(child)
}

fn keep_olu_focus() {
    keep_olu_focused();
}

fn with_window(address: &str, body: &str) -> Result<()> {
    eval(&format!(
        "local w = hl.get_window(\"address:{address}\"); if not w then error(\"missing asset window\") end; {body}"
    ))
}

fn eval(code: &str) -> Result<()> {
    let out = Command::new("hyprctl")
        .args(["eval", code])
        .stdin(Stdio::null())
        .output()
        .context("hyprctl eval")?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if !out.status.success() || text.contains("error:") {
        let _ = std::fs::write(
            crate::paths::runtime_dir().join("hypr-eval-error"),
            format!("{code}\n{text}"),
        );
        anyhow::bail!("hyprctl eval failed: {text}");
    }
    Ok(())
}

fn content_rect(x: f32, y: f32, width: f32, height: f32, media: bool) -> (i32, i32, i32, i32) {
    let screen = crate::grid::current_screen();
    let (ox, oy) = monitor_origin();
    let mut px = ox + (x * screen.logical_w as f32).round() as i32;
    let mut py = oy + (y * screen.logical_h as f32).round() as i32;
    let mut pw = (width * screen.logical_w as f32).round() as i32;
    let mut ph = (height * screen.logical_h as f32).round() as i32;
    if media {
        px -= PAD_LEFT;
        py -= PAD_TOP;
        pw += PAD_LEFT + PAD_RIGHT;
        ph += PAD_TOP + PAD_BOTTOM;
    }
    (px, py, pw.max(40), ph.max(40))
}

pub fn video_rect(fullscreen: bool) -> (i32, i32, i32, i32) {
    let screen = crate::grid::current_screen();
    let (ox, oy) = monitor_origin();
    if fullscreen {
        return (ox, oy, screen.logical_w, screen.logical_h);
    }
    let (x, y, w, h) = crate::browse::media_canvas();
    content_rect(x, y, w, h, true)
}

/// Size the video window to the picture so the player does not add black bars.
/// A zero picture size keeps the open canvas until the real size is known.
pub fn video_picture_rect(fullscreen: bool, picture_w: i32, picture_h: i32) -> (i32, i32, i32, i32) {
    let screen = crate::grid::current_screen();
    let (ox, oy) = monitor_origin();
    if fullscreen {
        return (ox, oy, screen.logical_w, screen.logical_h);
    }
    let (fx, fy, fw, fh) = crate::browse::media_canvas();
    let x = ox + (fx * screen.logical_w as f32).round() as i32;
    let y = oy + (fy * screen.logical_h as f32).round() as i32;
    let w = (fw * screen.logical_w as f32).round() as i32;
    let h = (fh * screen.logical_h as f32).round() as i32;
    fit_picture(x, y, w, h, picture_w, picture_h)
}

pub fn shadow_around(x: i32, y: i32, w: i32, h: i32) -> (i32, i32, i32, i32) {
    (
        x - PAD_LEFT,
        y - PAD_TOP,
        w + PAD_LEFT + PAD_RIGHT,
        h + PAD_TOP + PAD_BOTTOM,
    )
}

fn fit_picture(
    x: i32,
    y: i32,
    max_w: i32,
    max_h: i32,
    picture_w: i32,
    picture_h: i32,
) -> (i32, i32, i32, i32) {
    if picture_w <= 0 || picture_h <= 0 || max_w <= 0 || max_h <= 0 {
        return (x, y, max_w.max(40), max_h.max(40));
    }
    let scale = (max_w as f32 / picture_w as f32).min(max_h as f32 / picture_h as f32);
    let width = ((picture_w as f32 * scale).round() as i32).clamp(40, max_w);
    let height = ((picture_h as f32 * scale).round() as i32).clamp(40, max_h);
    let left = x + (max_w - width) / 2;
    let top = y + (max_h - height) / 2;
    (left, top, width, height)
}

fn monitor_origin() -> (i32, i32) {
    let Ok(out) = Command::new("hyprctl").args(["monitors", "-j"]).output() else {
        return (0, 0);
    };
    let Ok(parsed) = serde_json::from_slice::<Value>(&out.stdout) else {
        return (0, 0);
    };
    let Some(list) = parsed.as_array() else {
        return (0, 0);
    };
    let held = crate::workspace::talk_monitor();
    let chosen = list
        .iter()
        .find(|monitor| monitor["name"].as_str() == Some(held.as_str()))
        .or_else(|| list.iter().find(|monitor| monitor["focused"].as_bool() == Some(true)))
        .or_else(|| list.first());
    let Some(monitor) = chosen else {
        return (0, 0);
    };
    (
        monitor["x"].as_i64().unwrap_or(0) as i32,
        monitor["y"].as_i64().unwrap_or(0) as i32,
    )
}

fn patch_spec(path: &std::path::Path, patch: Value) -> Result<()> {
    let mut current: Value = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}));
    if let (Some(base), Some(extra)) = (current.as_object_mut(), patch.as_object()) {
        for (key, value) in extra {
            base.insert(key.clone(), value.clone());
        }
    }
    std::fs::write(path, current.to_string())?;
    crate::watch::bump_asset();
    Ok(())
}

fn asset_dir() -> std::path::PathBuf {
    crate::paths::runtime_dir().join("assets")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_windows_leave_room_for_the_left_light_shadow() {
        let (x, y, w, h) = content_rect(0.20, 0.16, 0.50, 0.50, true);
        let (bx, by, bw, bh) = content_rect(0.20, 0.16, 0.50, 0.50, false);
        assert!(x < bx && y < by);
        assert!(w > bw && h > bh);
    }

    #[test]
    fn a_wide_canvas_shrinks_to_the_video_picture() {
        let (x, y, w, h) = fit_picture(100, 40, 960, 400, 960, 540);
        assert_eq!((w, h), (711, 400));
        assert_eq!(x, 100 + (960 - 711) / 2);
        assert_eq!(y, 40);
        assert!((w as f32 / h as f32 - 960.0 / 540.0).abs() < 0.01);
    }
}
