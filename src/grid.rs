use std::process::Command;

pub const COLS: f32 = 12.0;
pub const ROWS: f32 = 8.0;
const GUTTER: f32 = 0.12;

#[derive(Debug, Clone)]
pub struct Screen {
    pub monitor: String,
    pub physical_w: i32,
    pub physical_h: i32,
    pub scale: f32,
    pub logical_w: i32,
    pub logical_h: i32,
}

pub fn current_screen() -> Screen {
    read_monitor().unwrap_or(Screen {
        monitor: "unknown".into(),
        physical_w: 1280,
        physical_h: 720,
        scale: 1.0,
        logical_w: 1280,
        logical_h: 720,
    })
}

fn read_monitor() -> Option<Screen> {
    let out = Command::new("hyprctl").args(["monitors", "-j"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let monitors: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let list = monitors.as_array()?;
    let chosen = list
        .iter()
        .find(|monitor| monitor["focused"].as_bool() == Some(true))
        .or_else(|| list.first())?;
    let mut physical_w = chosen["width"].as_i64()? as i32;
    let mut physical_h = chosen["height"].as_i64()? as i32;
    let transform = chosen["transform"].as_i64().unwrap_or(0);
    if matches!(transform, 1 | 3 | 5 | 7) {
        std::mem::swap(&mut physical_w, &mut physical_h);
    }
    let scale = chosen["scale"].as_f64().unwrap_or(1.0) as f32;
    let scale = if scale > 0.1 { scale } else { 1.0 };
    Some(Screen {
        monitor: chosen["name"].as_str().unwrap_or("unknown").to_string(),
        physical_w,
        physical_h,
        scale,
        logical_w: ((physical_w as f32) / scale).round() as i32,
        logical_h: ((physical_h as f32) / scale).round() as i32,
    })
}

pub fn tool_json() -> String {
    let screen = current_screen();
    let cell_w = (((crate::browse::PLAY_RIGHT - crate::browse::PLAY_LEFT) * screen.logical_w as f32) / COLS).round() as i32;
    let cell_h = (((crate::browse::PLAY_BOTTOM - crate::browse::PLAY_TOP) * screen.logical_h as f32) / ROWS).round() as i32;
    let body = serde_json::json!({
        "monitor": screen.monitor,
        "physical": [screen.physical_w, screen.physical_h],
        "scale": screen.scale,
        "logical": [screen.logical_w, screen.logical_h],
        "cols": COLS as i32,
        "rows": ROWS as i32,
        "cell_px": [cell_w, cell_h],
        "play": {
            "left": crate::browse::PLAY_LEFT,
            "top": crate::browse::PLAY_TOP,
            "right": crate::browse::PLAY_RIGHT,
            "bottom": crate::browse::PLAY_BOTTOM
        },
        "reserved_for_olu": {"cols": [0, 1], "rows": [6, 7]},
        "gutter": "leave one spare fraction of a cell inside each span",
        "image_min_span": [3, 2],
        "text_span": [3, 1],
        "free": "all cells except reserved_for_olu, until you place an item",
        "place_with": ["col", "row", "col_span", "row_span"],
        "rules": [
            "images and icons need at least 3 columns by 2 rows",
            "text needs at least 2 columns by 1 row",
            "do not overlap",
            "keep one gutter between separate items",
            "do not use reserved_for_olu",
            "news and articles are separate pieces: give each article its own space",
            "one subject, such as weather, is one organized display: keep related facts together and aligned, do not scatter them like news articles",
            "a diagram may be an imported SVG file; theme colors are optional for that diagram, not a hard rule",
            "every piece stays fully on the screen; nothing may cover or clip Olu",
            "photos may overlap each other, but each photo stays fully visible and clear of Olu",
            "leave the lower-left corner empty: Olu sits there and must stay fully visible"
        ]
    });
    let text = body.to_string();
    let _ = std::fs::create_dir_all(crate::paths::runtime_dir());
    let _ = std::fs::write(crate::paths::runtime_dir().join("grid.json"), &text);
    let _ = describe();
    text
}

pub fn check_placement(raw: &str) -> String {
    let parsed: serde_json::Value = match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(_) => {
            let start = raw.find('{').unwrap_or(0);
            let end = raw.rfind('}').unwrap_or(0);
            match serde_json::from_str(raw.get(start..=end).unwrap_or("")) {
                Ok(value) => value,
                Err(err) => return format!("bad json: {err}"),
            }
        }
    };
    let items = parsed["items"]
        .as_array()
        .or_else(|| parsed["articles"].as_array());
    let Some(items) = items else {
        return "no items".into();
    };
    let mut taken = vec![false; (COLS * ROWS) as usize];
    for col in 0..2 {
        for row in 6..8 {
            taken[(row * COLS as i32 + col) as usize] = true;
        }
    }
    for item in items {
        let col = item["col"].as_i64().unwrap_or(-1);
        let row = item["row"].as_i64().unwrap_or(-1);
        let col_span = item["col_span"].as_i64().unwrap_or(1);
        let row_span = item["row_span"].as_i64().unwrap_or(1);
        if col < 0 || row < 0 || col + col_span > COLS as i64 || row + row_span > ROWS as i64 {
            return format!("outside grid: col {col} row {row}");
        }
        let image = item["image"].as_str().unwrap_or("");
        let kind = item["kind"].as_str().unwrap_or("");
        if (!image.is_empty() || kind == "image") && (col_span < 3 || row_span < 2) {
            return format!("image too small at col {col} row {row}");
        }
        for y in row..row + row_span {
            for x in col..col + col_span {
                let index = (y * COLS as i64 + x) as usize;
                if taken[index] {
                    return format!("overlap or reserved cell at col {x} row {y}");
                }
                taken[index] = true;
            }
        }
    }
    "ok".into()
}

pub fn describe() -> String {
    let screen = current_screen();
    let text = format!(
        "Screen grid for this monitor.\n\
         Monitor: {monitor}\n\
         Physical pixels: {pw} x {ph}\n\
         Scale: {scale}\n\
         Logical screen: {lw} x {lh} pixels. Placement fractions map onto this logical screen, and the same fractions fit another monitor or resolution.\n\
         Play area: x {left} to {right}, y {top} to {bottom}, as fractions of the logical screen.\n\
         Play area pixels: {play_w} x {play_h} on this screen.\n\
         Grid: {cols} columns by {rows} rows inside the play area.\n\
         One cell: {cell_w} x {cell_h} logical pixels.\n\
         Column 0, row 0 is the top-left cell of the play area.\n\
         Place with col, row, col_span, and row_span. Leave a gutter inside each span.\n\
         Keep the lower-left corner free for Olu: columns 0-1 and rows 6-7. Every piece must stay fully on the screen. Nothing may cover or clip Olu.\n\
         Images and icons should span enough cells to stay readable. On this screen, a clear image is at least 3 columns by 2 rows.\n",
        monitor = screen.monitor,
        pw = screen.physical_w,
        ph = screen.physical_h,
        scale = screen.scale,
        lw = screen.logical_w,
        lh = screen.logical_h,
        left = crate::browse::PLAY_LEFT,
        right = crate::browse::PLAY_RIGHT,
        top = crate::browse::PLAY_TOP,
        bottom = crate::browse::PLAY_BOTTOM,
        play_w = ((crate::browse::PLAY_RIGHT - crate::browse::PLAY_LEFT) * screen.logical_w as f32).round() as i32,
        play_h = ((crate::browse::PLAY_BOTTOM - crate::browse::PLAY_TOP) * screen.logical_h as f32).round() as i32,
        cols = COLS as i32,
        rows = ROWS as i32,
        cell_w = (((crate::browse::PLAY_RIGHT - crate::browse::PLAY_LEFT) * screen.logical_w as f32) / COLS).round() as i32,
        cell_h = (((crate::browse::PLAY_BOTTOM - crate::browse::PLAY_TOP) * screen.logical_h as f32) / ROWS).round() as i32,
    );
    let _ = std::fs::write(crate::paths::runtime_dir().join("grid.txt"), &text);
    text
}

pub fn cell_rect(col: f32, row: f32, col_span: f32, row_span: f32) -> (f32, f32, f32, f32) {
    let play_w = crate::browse::PLAY_RIGHT - crate::browse::PLAY_LEFT;
    let play_h = crate::browse::PLAY_BOTTOM - crate::browse::PLAY_TOP;
    let cell_w = play_w / COLS;
    let cell_h = play_h / ROWS;
    let x = crate::browse::PLAY_LEFT + col * cell_w;
    let y = crate::browse::PLAY_TOP + row * cell_h;
    let width = (col_span * cell_w - cell_w * GUTTER).max(cell_w * 0.4);
    let height = (row_span * cell_h - cell_h * GUTTER).max(cell_h * 0.35);
    (x, y, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_cells_stay_inside_the_play_area() {
        let (x, y, width, height) = cell_rect(0.0, 0.0, 3.0, 2.0);
        assert!(x >= crate::browse::PLAY_LEFT);
        assert!(y >= crate::browse::PLAY_TOP);
        assert!(x + width <= crate::browse::PLAY_RIGHT);
        assert!(y + height <= crate::browse::PLAY_BOTTOM);
        let (x2, _, _, _) = cell_rect(3.0, 0.0, 3.0, 2.0);
        assert!(x2 > x + width);
    }
}
