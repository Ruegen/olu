use std::process::Command;

pub const COLS: f32 = 12.0;
pub const ROWS: f32 = 8.0;
const GUTTER: f32 = 0.04;
/// Photos and pictures should fill the open play area, not sit in a small stack.
pub const IMAGE_MIN_COLS: i64 = 8;
pub const IMAGE_MIN_ROWS: i64 = 6;
pub const IMAGE_PREF_COLS: f32 = 10.0;
pub const IMAGE_PREF_ROWS: f32 = 6.0;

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
    let held = crate::workspace::talk_monitor();
    let chosen = list
        .iter()
        .find(|monitor| monitor["name"].as_str() == Some(held.as_str()))
        .or_else(|| list.iter().find(|monitor| monitor["focused"].as_bool() == Some(true)))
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
        "gutter": "leave a thin spare fraction of a cell inside each span",
        "image_min_span": [IMAGE_MIN_COLS, IMAGE_MIN_ROWS],
        "image_span": [IMAGE_PREF_COLS as i32, IMAGE_PREF_ROWS as i32],
        "image_max_span": [COLS as i32, ROWS as i32],
        "text_span": [3, 1],
        "free": "all cells except reserved_for_olu, until you place an item",
        "place_with": ["col", "row", "col_span", "row_span"],
        "rules": [
            "images and pictures need at least 8 columns by 6 rows",
            "prefer about 10 columns by 6 rows for a photo or a standalone picture",
            "a photo or picture should fill the open play area so it can be read without squinting",
            "a photo or picture may use the full grid, as long as it stays fully visible and clear of Olu",
            "do not leave a wide empty margin around a small stack of photos or pictures",
            "text needs at least 2 columns by 1 row, and more rows when the words need them",
            "a written document can be one readable text window, with a picture on the same page when the request asks for one",
            "keep a document balanced: words and any picture stay fully visible, with room to read",
            "space text so each line can be read: leave at least one empty cell between separate text pieces",
            "do not overlap ordinary items",
            "a chart or diagram may overlap other pieces, including labels and marks drawn on it",
            "photos may overlap each other in a stack",
            "motion may be none, drift, pulse, rise, or spin; use motion on a chart mark or diagram piece when movement helps",
            "keep one gutter between separate items that are not a chart overlay",
            "do not use reserved_for_olu",
            "news and articles are separate pieces: give each article its own space",
            "one subject, such as weather, is one organized display: keep related facts together and aligned, do not scatter them like news articles",
            "a diagram may be an imported SVG file; theme colors are optional for that diagram, not a hard rule",
            "every piece stays fully on the screen; nothing may cover or clip Olu",
            "photos may overlap each other, but each photo stays fully visible and clear of Olu",
            "leave the lower-left corner empty: Olu sits there and must stay fully visible",
            "each asset is a floating Hyprland window over the talk desktop",
            "place and resize with col, row, col_span, and row_span; the window follows at once",
            "windows have no title bar and no border; the desktop adds a soft drop shadow with light from the left",
            "fade in and fade out are automatic; next carousels photos"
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
        let shape = item["shape"].as_str().unwrap_or("");
        let text = item["text"].as_str().unwrap_or("");
        if (!image.is_empty() || kind == "image")
            && (col_span < IMAGE_MIN_COLS || row_span < IMAGE_MIN_ROWS)
        {
            return format!("image too small at col {col} row {row}");
        }
        let overlay = crate::browse::piece_is_chart(kind) || crate::browse::piece_is_mark(kind, shape);
        let text_piece = crate::browse::piece_is_text(kind, text, image, shape);
        if text_piece && (col_span < 2 || row_span < 1) {
            return format!("text too small at col {col} row {row}");
        }
        for y in row..row + row_span {
            for x in col..col + col_span {
                let index = (y * COLS as i64 + x) as usize;
                let reserved = x < 2 && y >= 6;
                if reserved || (taken[index] && !overlay) {
                    return format!("overlap or reserved cell at col {x} row {y}");
                }
                taken[index] = true;
            }
        }
        if text_piece {
            // A neighboring text piece needs one free cell between them.
            let left = (col - 1).max(0);
            let top = (row - 1).max(0);
            let right = (col + col_span).min(COLS as i64);
            let bottom = (row + row_span).min(ROWS as i64);
            for y in top..bottom {
                for x in left..right {
                    let inside = x >= col && x < col + col_span && y >= row && y < row + row_span;
                    if inside {
                        continue;
                    }
                    let index = (y * COLS as i64 + x) as usize;
                    if taken[index] {
                        return format!("text too close at col {col} row {row}");
                    }
                }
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
         Keep the lower-left corner free for Omi: columns 0-1 and rows 6-7. Every piece must stay fully on the screen. Nothing may cover or clip Omi.\n\
         Images and pictures should fill the open play area so they can be read without squinting. On this screen, a clear image is at least 8 columns by 6 rows. Prefer about 10 columns by 6 rows. Do not leave a wide empty margin around a small stack. Every photo or picture must stay fully visible and clear of Olu.\n\
         Each asset is a floating window on the talk desktop. Place it with col, row, col_span, and row_span, and resize it the same way. The window has no title bar and no border. Fade is automatic. Next carousels photos. Olu stays fully visible unless fullscreen was asked.\n",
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

    #[test]
    fn preferred_image_span_is_larger_than_the_old_photo_size() {
        let (_, _, old_w, old_h) = cell_rect(2.0, 0.0, 4.0, 3.0);
        let (x, y, width, height) = cell_rect(1.0, 0.0, IMAGE_PREF_COLS, IMAGE_PREF_ROWS);
        assert!(width > old_w * 1.8, "preferred photo width {width} was not larger than {old_w}");
        assert!(height > old_h * 1.6, "preferred photo height {height} was not larger than {old_h}");
        assert!(width > 0.70, "preferred photo still left a wide empty margin: width {width}");
        assert!(height > 0.50, "preferred photo was still short: height {height}");
        assert!(x >= crate::browse::PLAY_LEFT);
        assert!(y >= crate::browse::PLAY_TOP);
        assert!(x + width <= crate::browse::PLAY_RIGHT);
        assert!(y + height <= crate::browse::PLAY_BOTTOM);
        let fitted = crate::browse::clamp_piece(x, y, width, height).expect("preferred photo fits with its shadow");
        assert!(crate::browse::piece_is_clear(fitted.0, fitted.1, fitted.2, fitted.3));
        assert!(fitted.2 > 0.65 && fitted.3 > 0.48, "shadow fit shrunk the preferred photo too far: {fitted:?}");
    }

    #[test]
    fn a_picture_may_fill_most_of_the_play_area() {
        let (x, y, width, height) = cell_rect(0.0, 0.0, COLS, 6.0);
        assert!(width > 0.80, "wide picture was only {width} of the screen");
        assert!(height > 0.50, "tall picture was only {height} of the screen");
        let fitted = crate::browse::clamp_piece(x, y, width, height).expect("wide picture fits with its shadow");
        assert!(crate::browse::piece_is_clear(fitted.0, fitted.1, fitted.2, fitted.3));
        assert!(fitted.2 > 0.70 && fitted.3 > 0.48, "shadow fit shrunk the wide picture too far: {fitted:?}");
        assert_eq!(
            check_placement(
                r#"{"items":[{"kind":"image","image":"/tmp/pic.jpg","col":0,"row":0,"col_span":12,"row_span":6}]}"#
            ),
            "ok"
        );
    }

    #[test]
    fn small_images_are_rejected_and_large_photos_are_accepted() {
        assert_eq!(
            check_placement(
                r#"{"items":[{"kind":"image","image":"/tmp/pic.jpg","col":2,"row":0,"col_span":4,"row_span":3}]}"#
            ),
            "image too small at col 2 row 0"
        );
        assert_eq!(
            check_placement(
                r#"{"items":[{"kind":"image","image":"/tmp/pic.jpg","col":2,"row":0,"col_span":7,"row_span":5}]}"#
            ),
            "image too small at col 2 row 0"
        );
        assert_eq!(
            check_placement(
                r#"{"items":[{"kind":"image","image":"/tmp/pic.jpg","col":1,"row":0,"col_span":10,"row_span":6}]}"#
            ),
            "ok"
        );
        assert_eq!(
            check_placement(
                r#"{"items":[{"kind":"image","image":"/tmp/pic.jpg","col":0,"row":0,"col_span":12,"row_span":8}]}"#
            ),
            "overlap or reserved cell at col 0 row 6"
        );
    }

    #[test]
    fn a_small_photo_is_grown_and_still_stays_clear_of_olu() {
        let (x, y, width, height) = cell_rect(2.0, 0.0, 4.0, 3.0);
        let (nx, ny, nw, nh) = enlarge_image(x, y, width, height);
        let (min_w, min_h) = image_min_size();
        assert!(nw + 0.001 >= min_w && nh + 0.001 >= min_h);
        assert!(nw > width && nh > height);
        let (ox, _, ow, _) = cell_rect(4.0, 0.0, 8.0, 6.0);
        let (kx, _, kw, _) = enlarge_image(ox, 0.14, ow, min_h);
        assert!((kx - ox).abs() < 0.001 && (kw - ow).abs() < 0.001, "an already large photo was moved");
        let fitted = crate::browse::clamp_piece(nx, ny, nw, nh).expect("grown photo fits");
        assert!(crate::browse::piece_is_clear(fitted.0, fitted.1, fitted.2, fitted.3));
        assert!(fitted.2 + 0.01 >= min_w && fitted.3 + 0.01 >= min_h);
    }
}

/// Smallest drawn size for a photo or picture, from the image minimum span.
pub fn image_min_size() -> (f32, f32) {
    let (_, _, width, height) = cell_rect(0.0, 0.0, IMAGE_MIN_COLS as f32, IMAGE_MIN_ROWS as f32);
    (width, height)
}

/// Grow a photo or picture to the minimum readable span when the agent still placed it small.
/// Photos already at that size keep their own place, so a stack can stay offset across the desktop.
pub fn enlarge_image(x: f32, y: f32, width: f32, height: f32) -> (f32, f32, f32, f32) {
    let (min_w, min_h) = image_min_size();
    let mut width = if width + 0.001 < min_w {
        min_w
    } else {
        width
    };
    let mut height = if height + 0.001 < min_h {
        min_h
    } else {
        height
    };
    width = width.min(crate::browse::PLAY_RIGHT - crate::browse::PLAY_LEFT);
    height = height.min(crate::browse::PLAY_BOTTOM - crate::browse::PLAY_TOP);
    let mut x = x;
    let mut y = y;
    if x + width > crate::browse::PLAY_RIGHT {
        x = crate::browse::PLAY_RIGHT - width;
    }
    if y + height > crate::browse::PLAY_BOTTOM {
        y = crate::browse::PLAY_BOTTOM - height;
    }
    x = x.max(crate::browse::PLAY_LEFT);
    y = y.max(crate::browse::PLAY_TOP);
    (x, y, width, height)
}
