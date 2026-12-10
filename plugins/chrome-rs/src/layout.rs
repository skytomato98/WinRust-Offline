// Flow layout: items -> positioned text/pictures/controls plus background rectangles.
// Blocks narrow the line box (margins, padding, borders, width/max-width, auto-centering); tables get real columns;
// floats sit at the left/right edge while following lines wrap around them.
// Also: inline-block atoms, row flexbox (grow/shrink/basis/wrap/gap/justify/align), relative/absolute positioning.
// shortcut: `bottom` of the page-level containing block is
// ignored, z-index is a paint layer per positioned box (no full stacking contexts), flex stretch = start; box insets are not counted in column min/max widths;
// a float that does not fit beside earlier floats drops below them instead of splitting lines.
use crate::{css::{BgSize, Grad, Len, Shadow, Track}, gfx::Fonts, render::{AbsSpec, BgPaint, FlexSpec, FloatSpec, GridSpec, Item, Table}};
use std::{cell::Cell, sync::Arc};

pub const MARGIN: f32 = 16.0;

/// Layer of boxes that stay in the viewport while the page scrolls (`position: fixed`); painted last, at screen coordinates.
pub const FIXED_Z: i64 = 16383 * ZK * ZK * ZK;

// A paint key is up to four base-32768 digits, outermost stacking context first, so an element inside a context with z-index 5
// can never paint above a sibling context with z-index 6 however large its own z-index is. In-flow content has digit 0,
// a positioned box 4*z+2 (auto sits above in-flow text, negative below it), `fixed` adds the digit 16383 on top.
const ZK: i64 = 32768;

fn zdigit(z: i32) -> i64 { 4 * z.clamp(-4000, 4000) as i64 + 2 }

/// Puts an item with key `q` inside a stacking context whose own digit is `d`: its digits move one place down, `d` becomes the top one.
fn zwrap(q: i64, d: i64) -> i64 { d * ZK * ZK * ZK + (q + ZK / 2).div_euclid(ZK) }

// shortcut: the viewport height for `position: fixed` offsets is a thread-local set by `layout_vh`; pass it down if layout ever runs on several threads at once
thread_local! { static VH: Cell<f32> = const { Cell::new(720.0) }; static GRP: Cell<u32> = const { Cell::new(0) }; }

fn next_grp() -> u32 { GRP.with(|g| { g.set(g.get() + 1); g.get() }) }

/// Text run, picture or form control placed on a line. For pictures and controls `size` is the height.
pub struct Placed {
    pub x: f32, pub base: f32, pub size: f32, pub w: f32, pub text: String, pub link: Option<usize>,
    pub color: u32, pub face: u16, pub ul: bool, pub img: Option<usize>, pub field: Option<usize>,
    pub lh: f32,
    pub z: i64,   // paint key (see `zwrap`)
    pub lim: f32, // sticky: how far the box may travel below its pin point (NAN = unlimited; negative = still open while laying out)
    pub grp: u32, // scroll container this item scrolls with (0 = none)
    pub ls: f32,  // letter-spacing in device px
    pub dy: f32,  // baseline shift up in device px (vertical-align: super/sub)
    pub st: f32,  // scroll offset (device px) from which this item is pinned to the viewport (position: fixed = 0, sticky); NAN = never
    pub node: usize, // DOM node the item belongs to (0 = none)
    /// inline-block content (placed text/rects relative to the atom's top-left), flattened into the output when the line is flushed
    pub blk: Option<Box<(Vec<Placed>, Vec<Rect>)>>,
}

/// Filled rectangle; `r` > 0 rounds the corners, `ring` > 0 draws only an outline of that thickness.
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32, pub color: u32, pub r: f32, pub ring: f32, pub node: usize, pub z: i64, pub a: u8, pub grad: Option<Arc<Grad>>, pub pic: Option<Pic>, pub st: f32,
    pub lim: f32, pub grp: u32,
    /// a scroll container's box (invisible): `grp` is its id and this the height of its content; NAN for every other rectangle
    pub scroll: f32 }

/// A background image placed inside its rectangle: tile size and offset in device px, repeat per axis.
#[derive(Clone, Copy)]
pub struct Pic { pub img: usize, pub w: f32, pub h: f32, pub ox: f32, pub oy: f32, pub rx: bool, pub ry: bool }

struct Out { placed: Vec<Placed>, rects: Vec<Rect>, pw: f32 }
impl Out { fn new(pw: f32) -> Out { Out { placed: vec![], rects: vec![], pw } } }

struct Region { node: usize, radius: f32, min_h: f32, pt: f32, pb: f32, bb: bool, scroll: bool, bgimg: Option<Arc<BgPaint>>, r0: usize, p0: usize, a: f32, clip: bool, shadow: Option<Shadow>, grad: Option<Arc<Grad>>, bg: Option<u32>, top: Option<f32>, x0: f32, x1: f32, saved: (f32, f32), borders: [Option<(f32, u32)>; 4], bw: [f32; 4] }

/// An active float: text must stay clear of `edge` until `bottom`.
struct Fl { right_side: bool, edge: f32, bottom: f32 }

fn px(size: f32, sc: f32) -> f32 { (size * sc).round().max(1.0) }

fn resolve(l: Len, avail: f32, sc: f32) -> f32 {
    match l { Len::Px(p) => p * sc, Len::Pct(p) => p / 100.0 * avail, Len::Mix(pc, p) => pc / 100.0 * avail + p * sc }
}

pub fn layout(items: &[Item], width: f32, sc: f32, f: &mut Fonts) -> (Vec<Placed>, Vec<Rect>, f32) { layout_vh(items, width, sc, 720.0 * sc, f) }

/// Like `layout`, with the viewport height (device px) that `position: fixed` offsets from the bottom refer to.
/// Output is sorted by paint layer (z, stable), so within one layer document order is kept.
pub fn layout_vh(items: &[Item], width: f32, sc: f32, vh: f32, f: &mut Fonts) -> (Vec<Placed>, Vec<Rect>, f32) {
    VH.with(|v| v.set(vh));
    GRP.with(|g| g.set(0));
    let m = MARGIN * sc;
    let mut out = Out::new(width);
    let end = block(items, m, width - m, m, sc, f, &mut out);
    out.placed.sort_by_key(|p| p.z);
    out.rects.sort_by_key(|r| r.z);
    (out.placed, out.rects, end + m)
}

/// Distinct paint keys in ascending order (always includes 0) with the ranges of `rects` and `placed` that carry each
/// (both are sorted by key): paint each layer's rectangles, then its text.
pub fn layers(placed: &[Placed], rects: &[Rect]) -> Vec<(i64, std::ops::Range<usize>, std::ops::Range<usize>)> {
    let mut z: Vec<i64> = placed.iter().map(|p| p.z).chain(rects.iter().map(|r| r.z)).chain([0]).collect();
    z.sort_unstable();
    z.dedup();
    z.into_iter().map(|k| (k, rects.partition_point(|r| r.z < k)..rects.partition_point(|r| r.z <= k), placed.partition_point(|p| p.z < k)..placed.partition_point(|p| p.z <= k))).collect()
}

/// A scroll container found in a layout: where its box is, and how tall its content is (device px).
#[derive(Clone, Copy)]
pub struct Group { pub node: usize, pub x: f32, pub y: f32, pub w: f32, pub h: f32, pub content_h: f32 }

pub fn groups(rects: &[Rect]) -> std::collections::HashMap<u32, Group> {
    rects.iter().filter(|r| r.scroll.is_finite()).map(|r| (r.grp, Group { node: r.node, x: r.x, y: r.y, w: r.w, h: r.h, content_h: r.scroll })).collect()
}

/// Tags the content of a scroll container (everything laid out since `p0`/`r0` that is not already in an inner one).
fn mark_group(out: &mut Out, p0: usize, r0: usize, id: u32) {
    let (p0, r0) = (p0.min(out.placed.len()), r0.min(out.rects.len()));
    for p in &mut out.placed[p0..] { if p.grp == 0 { p.grp = id; } }
    for r in &mut out.rects[r0..] { if r.grp == 0 && r.scroll.is_nan() { r.grp = id; } }
}

/// Sticky boxes inside a container that ends at `bottom` may travel only that far: converts their open `lim` (minus the box's bottom edge).
fn close_lims(out: &mut Out, p0: usize, r0: usize, bottom: f32) {
    let (p0, r0) = (p0.min(out.placed.len()), r0.min(out.rects.len()));
    for p in &mut out.placed[p0..] { if p.lim < 0.0 { p.lim = (bottom + p.lim).max(0.0); } }
    for r in &mut out.rects[r0..] { if r.lim < 0.0 { r.lim = (bottom + r.lim).max(0.0); } }
}

/// Translucent layers that fake a blurred `box-shadow`: the outermost is the largest and the faintest.
fn shadow_rects(sh: &Shadow, x: f32, y: f32, w: f32, h: f32, radius: f32) -> Vec<Rect> {
    let n = ((sh.blur / 2.0).ceil() as i32).clamp(1, 8);
    (0..n).map(|i| {
        let grow = sh.spread + sh.blur / 2.0 - sh.blur * i as f32 / n as f32;
        Rect { x: x + sh.dx - grow, y: y + sh.dy - grow, w: (w + 2.0 * grow).max(0.0), h: (h + 2.0 * grow).max(0.0), color: sh.color, r: if radius > 0.0 { radius + grow.max(0.0) } else { 0.0 }, ring: 0.0, node: 0, z: 0, a: (sh.a / n as f32 * 255.0).round().clamp(1.0, 255.0) as u8, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN }
    }).collect()
}

/// `overflow: hidden` with a fixed height: drops text that starts below `bottom` and trims rectangles to it.
fn clip_to(out: &mut Out, p0: usize, r0: usize, bottom: f32) {
    let p0 = p0.min(out.placed.len());
    let tail: Vec<Placed> = out.placed.drain(p0..).filter(|p| p.base <= bottom + 0.5).collect();
    out.placed.extend(tail);
    let r0 = r0.min(out.rects.len());
    let tail: Vec<Rect> = out.rects.drain(r0..).filter(|q| q.y < bottom).map(|mut q| { q.h = q.h.min(bottom - q.y); q }).collect();
    out.rects.extend(tail);
}

/// Leading and trailing vertical margins (device px) of a flex or grid item's list.
fn edge_gaps(items: &[Item], sc: f32) -> (f32, f32) {
    let g = |i: Option<&Item>| if let Some(Item::Break(g)) = i { g * sc } else { 0.0 };
    (g(items.first()), g(items.last()))
}

/// Tile size and offset of a background image inside a `w` x `h` box (device px).
fn resolve_pic(bp: &BgPaint, w: f32, h: f32, sc: f32) -> Pic {
    let (nw, nh) = ((bp.nw * sc).max(1.0), (bp.nh * sc).max(1.0));
    let (tw, th) = match bp.size {
        BgSize::Auto => (nw, nh),
        BgSize::Cover => { let k = (w / nw).max(h / nh); (nw * k, nh * k) }
        BgSize::Contain => { let k = (w / nw).min(h / nh); (nw * k, nh * k) }
        BgSize::Fixed(a, b) => match (a.map(|l| resolve(l, w, sc)), b.map(|l| resolve(l, h, sc))) {
            (Some(x), Some(y)) => (x, y),
            (Some(x), None) => (x, x * nh / nw),
            (None, Some(y)) => (y * nw / nh, y),
            _ => (nw, nh),
        },
    };
    let (tw, th) = (tw.max(1.0), th.max(1.0));
    let at = |l: Len, room: f32, whole: f32| if let Len::Pct(p) = l { (whole - room) * p / 100.0 } else { resolve(l, whole, sc) };
    Pic { img: bp.img, w: tw, h: th, ox: at(bp.pos[0], tw, w), oy: at(bp.pos[1], th, h), rx: bp.repeat.0, ry: bp.repeat.1 }
}

fn rtl_char(c: char) -> bool { matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x200F | 0x202B | 0x202E | 0x2067 | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF) }

fn mirrored(c: char) -> char { match c { '(' => ')', ')' => '(', '[' => ']', ']' => '[', '{' => '}', '}' => '{', '<' => '>', '>' => '<', '\u{ab}' => '\u{bb}', '\u{bb}' => '\u{ab}', c => c } }

/// UAX #9 on one line of words (a picture or control is one neutral object). Words are reordered visually (rule L2 on word levels),
/// words at an odd level get mirrored brackets (shaped scripts are mirrored by the shaper already); returns true for an RTL paragraph.
fn bidi_reorder(line: &mut Vec<Placed>) -> bool {
    use unicode_bidi::{BidiInfo, Level};
    let (mut text, mut spans) = (String::new(), Vec::with_capacity(line.len()));
    for (i, p) in line.iter().enumerate() {
        if i > 0 { text.push(' '); }
        let a = text.len();
        if p.text.is_empty() { text.push('\u{FFFC}'); } else { text.push_str(&p.text); }
        spans.push(a..text.len());
    }
    let info = BidiInfo::new(&text, None);
    let Some(para) = info.paragraphs.first() else { return false };
    let base = para.level.is_rtl();
    let levels: Vec<Level> = spans.iter().map(|s| info.levels[s.clone()].iter().copied().max().unwrap_or(para.level)).collect();
    if levels.iter().all(|l| *l == Level::ltr()) { return false; }
    let n = line.len();
    let x0 = line.iter().fold(f32::MAX, |m, p| m.min(p.x));
    let gaps: Vec<f32> = (0..n).map(|i| if i == 0 { 0.0 } else { (line[i].x - (line[i - 1].x + line[i - 1].w)).max(0.0) }).collect();
    let space = gaps.iter().copied().find(|g| *g > 0.0).unwrap_or(0.0);
    let order = BidiInfo::reorder_visual(&levels);
    let (mut x, mut new_x) = (x0, vec![0f32; n]);
    for (k, &i) in order.iter().enumerate() {
        if k > 0 { let prev = order[k - 1]; x += if i == prev + 1 { gaps[i] } else if prev == i + 1 { gaps[prev] } else { space }; }
        new_x[i] = x;
        x += line[i].w;
    }
    for (i, p) in line.iter_mut().enumerate() {
        p.x = new_x[i];
        if levels[i].is_rtl() && !crate::gfx::complex(&p.text) && p.text.chars().any(|c| mirrored(c) != c) { p.text = p.text.chars().map(mirrored).collect(); }
    }
    base
}

/// Moves the finished line down to the baseline `y + tallest` and applies text-align inside the line box.
fn flush_line(line: &mut Vec<Placed>, out: &mut Out, y: &mut f32, right: f32, align: u8) {
    if line.is_empty() { return; }
    let h = line.iter().fold(0f32, |m, p| m.max(p.size));
    let adv = line.iter().fold(0f32, |m, p| m.max(p.size * p.lh));
    let lead = (adv - h * 1.35) / 2.0; // half-leading when line-height differs from the 1.35 default
    // Bidi: UAX #9 over the words of the line decides the paragraph direction and each word's embedding level.
    let rtl = if line.iter().any(|p| p.text.chars().any(rtl_char)) { bidi_reorder(line) } else { false };
    let last = line.iter().max_by(|a, b| (a.x + a.w).total_cmp(&(b.x + b.w))).map_or(0.0, |p| p.x + p.w);
    let free = (right - last).max(0.0);
    let shift = match align { 1 => free / 2.0, 2 => free, _ if rtl => free, _ => 0.0 };
    for mut p in line.drain(..) {
        p.base = *y + h + lead - p.dy;
        p.x += shift;
        if let Some(b) = p.blk.take() {
            let (dx, dy) = (p.x, p.base - p.size);
            out.placed.extend(b.0.into_iter().map(|mut q| { q.x += dx; q.base += dy; q }));
            out.rects.extend(b.1.into_iter().map(|mut r| { r.x += dx; r.y += dy; r }));
        } else { out.placed.push(p); }
    }
    *y += adv;
}

/// Line box [l, r] at height `y` after subtracting active floats.
fn eff(floats: &[Fl], y: f32, left: f32, right: f32) -> (f32, f32) {
    let (mut l, mut r) = (left, right);
    for f in floats.iter().filter(|f| f.bottom > y) {
        if f.right_side { r = r.min(f.edge); } else { l = l.max(f.edge); }
    }
    (l, r.max(l + 20.0))
}

fn border_rects(rects: &mut Vec<Rect>, r: &Region, y_end: f32) -> f32 {
    let Some(top) = r.top else { return 0.0 };
    let [bt, br, bb, bl] = r.bw;
    let (w, h) = (r.x1 - r.x0, y_end - top);
    if let (true, [Some(a), Some(b), Some(c), Some(d)]) = (r.radius > 0.0, r.borders) {
        if a == b && b == c && c == d { // one rounded ring instead of four straight sides
            rects.push(Rect { x: r.x0, y: top - bt, w, h: h + bt + bb, color: a.1, r: r.radius, ring: bt, node: r.node, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN });
            return bb;
        }
    }
    let side = |rects: &mut Vec<Rect>, b: Option<(f32, u32)>, x: f32, y: f32, w: f32, h: f32| if let Some((_, c)) = b { rects.push(Rect { x, y, w, h, color: c, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN }); };
    side(rects, r.borders[0], r.x0, top - bt, w, bt);
    side(rects, r.borders[2], r.x0, y_end, w, bb);
    side(rects, r.borders[3], r.x0, top - bt, bl, h + bt + bb);
    side(rects, r.borders[1], r.x1 - br, top - bt, br, h + bt + bb);
    bb
}

/// Lays `items` out between `left0` and `right0` starting at `y0`; returns the y after the last line.
fn block<'a>(items: &'a [Item], left0: f32, right0: f32, y0: f32, sc: f32, f: &mut Fonts, out: &mut Out) -> f32 {
    let (mut left, mut right) = (left0, right0);
    let mut line: Vec<Placed> = vec![];
    let (mut x, mut y, mut gap, mut align) = (left, y0, 0f32, 0u8);
    let (mut cur_l, mut cur_r) = (left, right);
    let (sp0, sr0) = (out.placed.len(), out.rects.len());
    let mut soft_last = false; // the last word on the line ended with a soft hyphen (shown only when the line breaks there)
    let mut regions: Vec<Region> = vec![];
    let mut floats: Vec<Fl> = vec![];
    let mut pos: Vec<Pos<'a>> = vec![];
    macro_rules! flush { () => { flush_line(&mut line, out, &mut y, cur_r, align) }; }
    macro_rules! mark_tops { ($y:expr) => { for r in regions.iter_mut().filter(|r| r.top.is_none()) { r.top = Some($y); } for p in pos.iter_mut().filter(|p| p.top.is_none()) { p.top = Some($y); } }; }
    for it in items {
        match it {
            Item::Break(g) => { flush!(); gap = gap.max(g * sc); }
            Item::Box(b) => {
                flush!();
                let avail = right - left;
                let bw = b.borders.map(|o| o.map_or(0.0, |(w, _)| (w * sc).round().max(1.0)));
                let (inl, inr, pl, pr) = (b.ml * sc, b.mr * sc, b.pl * sc + bw[3], b.pr * sc + bw[1]);
                let inner = (avail - inl - inr - pl - pr).max(20.0);
                let mut w = inner;
                let trim = if b.bb { pl + pr } else { 0.0 }; // border-box: width includes padding and borders
                if let Some(wd) = b.width { w = (resolve(wd, avail, sc) - trim).max(0.0); }
                if let Some(mw) = b.max_width { w = w.min((resolve(mw, avail, sc) - trim).max(0.0)); }
                w = w.clamp(20.0, inner);
                let extra = (inner - w).max(0.0);
                let off = if b.auto_l && b.auto_r { extra / 2.0 } else if b.auto_l { extra } else { 0.0 };
                let bx0 = left + inl + off;
                let starts_now = b.min_h > 0.0 || b.pt > 0.0 || b.pb > 0.0 || b.shadow.is_some() || b.bgimg.is_some();
                if starts_now { // a fixed-height or padded box starts here even when it holds no flow content
                    if gap > 0.0 && y > y0 + 0.5 { y += gap; }
                    gap = 0.0;
                }
                regions.push(Region { node: b.node, radius: b.radius * sc, min_h: b.min_h * sc, pt: b.pt * sc, pb: b.pb * sc, bb: b.bb, scroll: b.scroll, bgimg: b.bgimg.clone(), r0: out.rects.len(), p0: out.placed.len(), a: b.bg_a, clip: b.clip, shadow: b.shadow, grad: b.grad.clone(), bg: b.bg, top: starts_now.then_some(y), x0: bx0, x1: bx0 + pl + w + pr, saved: (left, right), borders: b.borders, bw });
                left = bx0 + pl;
                right = left + w;
                (cur_l, cur_r) = (left, right);
                y += b.pt * sc;
            }
            Item::BoxEnd => {
                flush!();
                if let Some(mut r) = regions.pop() {
                    y += r.pb;
                    let mut content_h = f32::NAN; // overflow: auto|scroll with a fixed height: the box keeps its height, the content scrolls inside
                    if r.min_h > 0.0 {
                        let top = *r.top.get_or_insert(y);
                        let need = top + if r.bb { r.min_h } else { r.pt + r.min_h + r.pb };
                        if r.scroll { content_h = (y - top).max(0.0); }
                        y = if r.clip || r.scroll { need } else { y.max(need) };
                    }
                    if let (true, Some(top)) = (r.clip, r.top) { clip_to(out, r.p0, r.r0, y.max(top)); }
                    close_lims(out, r.p0, r.r0, y);
                    if let Some(top) = r.top {
                        let at = r.r0.min(out.rects.len());
                        let mut under: Vec<Rect> = vec![];
                        if let Some(sh) = &r.shadow { under.extend(shadow_rects(sh, r.x0, top, r.x1 - r.x0, y - top, r.radius)); }
                        if let Some(color) = r.bg { under.push(Rect { x: r.x0, y: top, w: r.x1 - r.x0, h: y - top, color, r: r.radius, ring: 0.0, node: r.node, z: 0, a: (r.a * 255.0).round().clamp(0.0, 255.0) as u8, grad: r.grad.clone(), pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN }); }
                        if let Some(bp) = &r.bgimg { under.push(Rect { x: r.x0, y: top, w: r.x1 - r.x0, h: y - top, color: 0, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: Some(resolve_pic(bp, r.x1 - r.x0, y - top, sc)), st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN }); }
                        let marker = |grp: u32, scroll: f32| Rect { x: r.x0, y: top, w: r.x1 - r.x0, h: y - top, color: 0, r: 0.0, ring: 0.0, node: r.node, z: 0, a: 0, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp, scroll };
                        if content_h.is_finite() {
                            let id = next_grp();
                            mark_group(out, r.p0, r.r0, id);
                            under.push(marker(id, content_h));
                        } else if r.bg.is_none() && r.node != 0 { under.push(marker(0, f32::NAN)); } // box geometry for hit-testing and getBoundingClientRect
                        out.rects.splice(at..at, under);
                    }
                    y += border_rects(&mut out.rects, &r, y);
                    (left, right) = r.saved;
                    (cur_l, cur_r) = (left, right);
                }
            }
            Item::Table(t) => {
                flush!();
                if gap > 0.0 && y > y0 + 0.5 { y += gap; }
                gap = 0.0;
                mark_tops!(y);
                let (l, r) = eff(&floats, y, left, right);
                y = table(t, l, r, y, sc, f, out);
            }
            Item::Float(fl) => {
                flush!();
                if gap > 0.0 && y > y0 + 0.5 { y += gap; }
                gap = 0.0;
                mark_tops!(y);
                let avail = right - left;
                let w = spec_width(fl, avail, sc, f);
                let mut fy = y;
                loop {
                    let (l2, r2) = eff(&floats, fy, left, right);
                    let active_bottom = floats.iter().filter(|f| f.bottom > fy).map(|f| f.bottom).fold(f32::MAX, f32::min);
                    if w <= r2 - l2 + 0.5 || active_bottom == f32::MAX { break; }
                    fy = active_bottom;
                }
                let (l2, r2) = eff(&floats, fy, left, right);
                let fx = if fl.right { r2 - w } else { l2 };
                let end = block(&fl.items, fx, fx + w, fy, sc, f, out);
                let spacing = 8.0 * sc;
                floats.push(Fl { right_side: fl.right, edge: if fl.right { fx - spacing } else { fx + w + spacing }, bottom: end });
            }
            Item::Clear(bits) => {
                flush!();
                for fl in floats.iter().filter(|fl| (bits & 1 != 0 && !fl.right_side) || (bits & 2 != 0 && fl.right_side)) { y = y.max(fl.bottom); }
            }
            Item::Rule(color) => {
                flush!();
                if gap > 0.0 && y > y0 + 0.5 { y += gap; }
                gap = 0.0;
                mark_tops!(y);
                let (l, r) = eff(&floats, y, left, right);
                let h = sc.round().max(1.0);
                out.rects.push(Rect { x: l, y, w: r - l, h, color: *color, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN });
                y += h + 2.0 * sc;
            }
            Item::Flex(sp) => {
                flush!();
                if gap > 0.0 && y > y0 + 0.5 { y += gap; }
                gap = 0.0;
                mark_tops!(y);
                let (l, r) = eff(&floats, y, left, right);
                y = flex(sp, l, r, y, sc, f, out);
            }
            Item::RelStart(off, z, sticky) => {
                let off = (*off, *z, *sticky);
                flush!();
                if gap > 0.0 && y > y0 + 0.5 { y += gap; }
                gap = 0.0;
                pos.push(Pos { x0: left, x1: right, top: Some(y), p0: out.placed.len(), r0: out.rects.len(), off: off.0, z: off.1, sticky: off.2, pending: vec![] });
            }
            Item::RelEnd => {
                flush!();
                if let Some(p) = pos.pop() { close_pos(p, y, sc, f, out); }
            }
            Item::Abs(a) => if a.fixed {
                let (pw, vh) = (out.pw, VH.with(Cell::get));
                place_abs(a, (0.0, 0.0, pw, Some(vh)), (left, y), sc, f, out);
            } else {
                match pos.last_mut() {
                    Some(p) => p.pending.push((a, left, y)),
                    None => { let pw = out.pw; place_abs(a, (0.0, 0.0, pw, None), (left, y), sc, f, out); }
                }
            },
            Item::Grid(sp) => {
                flush!();
                if gap > 0.0 && y > y0 + 0.5 { y += gap; }
                gap = 0.0;
                mark_tops!(y);
                let (l, r) = eff(&floats, y, left, right);
                y = grid_layout(sp, l, r, y, sc, f, out);
            }
            Item::Word { .. } | Item::Image { .. } | Item::Field { .. } | Item::InlineBlock(_) => {
                let soft = matches!(it, Item::Word { text, .. } if text.ends_with('\u{ad}'));
                let (size, w, space, indent, a, text, color, face, ul, link, img, field, lh, node, blk, ls, dy) = match it {
                    Item::Word { text, size, color, bold, italic, fam, ul, mono, link, space, indent, align, lh, node, ls, dy } => {
                        let size = px(*size, sc);
                        let face = crate::gfx::face(*bold, *italic, *mono, *fam);
                        let ls = ls * sc;
                        let text = text.trim_end_matches('\u{ad}');
                        (size, f.width_f(text, size, face) + ls * text.chars().count() as f32, *space, *indent, *align, text.to_string(), *color, face, *ul, *link, None, None, *lh, *node, None, ls, dy * size)
                    }
                    Item::Image { img, w, h, link, indent, align, node, va, alpha, pct } => {
                        let (mut w, mut h) = (w * sc, h * sc);
                        let avail = cur_r - cur_l - indent * sc;
                        if let (Some(p), true) = (pct, w > 0.0) { let nw = avail * p / 100.0; h *= nw / w; w = nw; }
                        if w > avail && avail > 0.0 { h *= avail / w; w = avail; }
                        // vertical-align: middle centers the picture on the baseline plus half the x-height; top/bottom keep the baseline
                        let dy = if *va == 1 { 4.0 * sc - h / 2.0 } else { 0.0 };
                        (h.max(1.0), w, false, *indent, *align, String::new(), ((alpha * 255.0).round() as u32).clamp(1, 255), 0, false, *link, Some(*img), None, 1.35, *node, None, 0.0, dy)
                    }
                    Item::Field { idx, w, h, indent, align, node } => {
                        let (w, h) = ((w * sc).min(cur_r - cur_l - indent * sc).max(20.0), h * sc);
                        (h, w, true, *indent, *align, String::new(), 0, 0, false, None, None, Some(*idx), 1.35, *node, None, 0.0, 0.0)
                    }
                    Item::InlineBlock(fl) => {
                        let w = spec_width(fl, (right - left).max(20.0), sc, f);
                        let mut tmp = Out::new(out.pw);
                        let h = block(&fl.items, 0.0, w, 0.0, sc, f, &mut tmp).max(1.0);
                        (h, w, true, 0.0, align, String::new(), 0, 0, false, None, None, None, 1.35, 0, Some(Box::new((tmp.placed, tmp.rects))), 0.0, 0.0)
                    }
                    _ => unreachable!(),
                };
                let mut sp = if space && !line.is_empty() { f.width(" ", size) } else { 0.0 };
                if !line.is_empty() && x + sp + w > cur_r {
                    if soft_last { if let Some(l) = line.last_mut() { let hw = f.width("-", l.size); l.text.push('-'); l.w += hw; } }
                    flush!();
                    sp = 0.0;
                }
                if line.is_empty() {
                    if gap > 0.0 && y > y0 + 0.5 { y += gap; }
                    gap = 0.0;
                    (cur_l, cur_r) = eff(&floats, y, left, right);
                    x = cur_l + indent * sc;
                    align = a;
                    mark_tops!(y);
                } else { x += sp; }
                line.push(Placed { x, base: 0.0, size, w, text, link, color, face, ul, img, field, lh, node, blk, z: 0, ls, dy, st: f32::NAN, lim: f32::NAN, grp: 0 });
                soft_last = soft;
                x += w;
            }
        }
    }
    flush!();
    // a box left open by malformed item streams still closes cleanly
    for r in regions.drain(..) {
        if let (Some(color), Some(top)) = (r.bg, r.top) { out.rects.push(Rect { x: r.x0, y: top, w: r.x1 - r.x0, h: y - top, color, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN }); }
    }
    for p in pos.drain(..) { close_pos(p, y, sc, f, out); }
    close_lims(out, sp0, sr0, y);
    // content that is shorter than a float it contains still ends below it, like a cleared container would
    floats.iter().map(|f| f.bottom).fold(y, f32::max)
}

/// (min-content, max-content) width of an item list: longest word / longest unwrapped line.
fn measure(items: &[Item], sc: f32, f: &mut Fonts) -> (f32, f32) {
    let (mut min, mut maxw, mut line, mut first) = (0f32, 0f32, 0f32, true);
    for it in items {
        match it {
            Item::Word { text, size, space, bold, italic, fam, mono, ls, .. } => {
                let s = px(*size, sc);
                let text = text.trim_end_matches('\u{ad}');
                let w = f.width_f(text, s, crate::gfx::face(*bold, *italic, *mono, *fam)) + ls * sc * text.chars().count() as f32;
                line += if *space && !first { f.width(" ", s) } else { 0.0 } + w;
                min = min.max(w);
                first = false;
            }
            Item::Image { w, .. } | Item::Field { w, .. } => { line += w * sc; min = min.max(w * sc); first = false; }
            Item::Break(_) | Item::Rule(_) | Item::Clear(_) => { maxw = maxw.max(line); line = 0.0; first = true; }
            Item::Table(t) => {
                let (cmin, cmax) = col_metrics(t, sc, f);
                let sp = t.spacing * sc * (cmin.len() as f32 + 1.0);
                min = min.max(cmin.iter().sum::<f32>() + sp);
                maxw = maxw.max(line).max(cmax.iter().sum::<f32>() + sp);
                line = 0.0;
                first = true;
            }
            Item::InlineBlock(fl) => {
                let (mn, mx) = measure(&fl.items, sc, f);
                let inset = box_inset(&fl.items, sc);
                line += if first { 0.0 } else { f.width(" ", 16.0 * sc) } + mx + inset;
                min = min.max(mn + inset);
                first = false;
            }
            Item::Flex(sp) => {
                let ms: Vec<(f32, f32)> = sp.items.iter().map(|i| { let (a, b) = measure(&i.items, sc, f); let n = box_inset(&i.items, sc); (a + n, b + n) }).collect();
                let g = sp.gap * sc * ms.len().saturating_sub(1) as f32;
                if sp.col {
                    min = min.max(ms.iter().fold(0f32, |m, x| m.max(x.0)));
                    maxw = maxw.max(line).max(ms.iter().fold(0f32, |m, x| m.max(x.1)));
                    line = 0.0;
                    first = true;
                    continue;
                }
                min = min.max(if sp.wrap { ms.iter().fold(0f32, |m, x| m.max(x.0)) } else { ms.iter().map(|x| x.0).sum::<f32>() + g });
                maxw = maxw.max(line).max(ms.iter().map(|x| x.1).sum::<f32>() + g);
                line = 0.0;
                first = true;
            }
            Item::Grid(sp) => {
                let ms: Vec<(f32, f32)> = sp.items.iter().map(|i| { let (a, b) = measure(&i.items, sc, f); let n = box_inset(&i.items, sc); (a + n, b + n) }).collect();
                min = min.max(ms.iter().fold(0f32, |m, x| m.max(x.0)));
                maxw = maxw.max(line).max(ms.iter().map(|x| x.1).sum::<f32>() + sp.col_gap * sc * ms.len().saturating_sub(1) as f32);
                line = 0.0;
                first = true;
            }
            Item::Box(_) | Item::BoxEnd | Item::Float(_) | Item::Abs(_) | Item::RelStart(..) | Item::RelEnd => {}
        }
    }
    (min, maxw.max(line))
}

/// Horizontal margin + padding of a leading Box item.
fn box_inset(items: &[Item], sc: f32) -> f32 {
    // the Box follows the element's top-margin Break
    items.iter().take_while(|i| matches!(i, Item::Break(_) | Item::Box(_))).find_map(|i| if let Item::Box(b) = i { Some((b.ml + b.mr + b.pl + b.pr) * sc) } else { None }).unwrap_or(0.0)
}

/// Outer width of a float / inline-block: explicit width or shrink-to-fit within `avail`.
fn spec_width(fl: &FloatSpec, avail: f32, sc: f32, f: &mut Fonts) -> f32 {
    let (mn, mx) = measure(&fl.items, sc, f);
    let inset = box_inset(&fl.items, sc);
    let mut w = match fl.width { Some(wd) => resolve(wd, avail, sc), None => (mx + inset).min(avail).max((mn + inset).min(avail)) };
    if let Some(m) = fl.max_width { w = w.min(resolve(m, avail, sc)); }
    w.clamp(20.0, avail.max(20.0))
}

/// Open `position:relative` box: its content range in the output and the absolutes waiting for its final height.
struct Pos<'a> { x0: f32, x1: f32, top: Option<f32>, p0: usize, r0: usize, off: [Option<Len>; 4], z: i32, sticky: bool, pending: Vec<(&'a AbsSpec, f32, f32)> }

fn close_pos(p: Pos, y: f32, sc: f32, f: &mut Fonts, out: &mut Out) {
    let top = p.top.unwrap_or(y);
    for (a, sx, sy) in &p.pending { place_abs(a, (p.x0, top, p.x1, Some(y)), (*sx, *sy), sc, f, out); }
    let w = p.x1 - p.x0;
    let off = |i: usize| p.off[i].map(|l| resolve(l, w, sc));
    let (dx, dy) = if p.sticky { (0.0, 0.0) } else { (off(3).or(off(1).map(|v| -v)).unwrap_or(0.0), off(0).or(off(2).map(|v| -v)).unwrap_or(0.0)) };
    let (p0, r0) = (p.p0.min(out.placed.len()), p.r0.min(out.rects.len()));
    if dx != 0.0 || dy != 0.0 {
        for q in &mut out.placed[p0..] { q.x += dx; q.base += dy; }
        for r in &mut out.rects[r0..] { r.x += dx; r.y += dy; }
    }
    if p.sticky { // pinned by the painter once the page scrolls past where the box would leave the top offset
        let st = top - off(0).unwrap_or(0.0);
        for q in &mut out.placed[p0..] { if q.st.is_nan() { q.st = st; q.lim = -y; } }
        for r in &mut out.rects[r0..] { if r.st.is_nan() { r.st = st; r.lim = -y; } }
    }
    if p.z != 0 { // a stacking context: its whole content moves to the layer of its z-index
        let d = zdigit(p.z);
        for q in &mut out.placed[p0..] { q.z = zwrap(q.z, d); }
        for r in &mut out.rects[r0..] { r.z = zwrap(r.z, d); }
    }
}

/// Places a `position:absolute` box in the containing block (x0, top, x1, bottom); `st` is its static position.
fn place_abs(a: &AbsSpec, cb: (f32, f32, f32, Option<f32>), st: (f32, f32), sc: f32, f: &mut Fonts, out: &mut Out) {
    let (cx0, ct, cx1, cbot) = cb;
    let cw = (cx1 - cx0).max(20.0);
    let off = |i: usize| a.off[i].map(|l| resolve(l, cw, sc));
    let (t, r, b, l) = (off(0), off(1), off(2), off(3));
    let (mn, mx) = measure(&a.items, sc, f);
    let inset = box_inset(&a.items, sc);
    let room = (cw - l.unwrap_or(0.0) - r.unwrap_or(0.0)).max(20.0);
    let mut w = match (a.width, l, r) {
        (Some(wd), _, _) => resolve(wd, cw, sc),
        (None, Some(l), Some(r)) => cw - l - r,
        _ => (mx + inset).max(mn + inset).min(room),
    };
    if let Some(m) = a.max_width { w = w.min(resolve(m, cw, sc)); }
    let w = w.clamp(20.0, cw.max(20.0));
    let x = match (l, r) { (Some(l), _) => cx0 + l, (None, Some(r)) => cx1 - r - w, _ => st.0 };
    let mut tmp = Out::new(out.pw);
    let h = block(&a.items, x, x + w, 0.0, sc, f, &mut tmp);
    let y = match (t, b, cbot) { (Some(t), _, _) => ct + t, (None, Some(b), Some(bot)) => bot - b - h, _ => st.1 };
    // positioned boxes paint above in-flow content, by z-index, as a stacking context of their own; fixed ones also stay in the viewport
    let (d, pin) = (zdigit(a.z), if a.fixed { 0.0 } else { f32::NAN });
    let wrap = |z: i64| { let z = zwrap(z, d); if a.fixed { zwrap(z, 16383) } else { z } };
    out.placed.extend(tmp.placed.into_iter().map(|mut p| { p.base += y; p.z = wrap(p.z); if p.st.is_nan() { p.st = pin; } else if !a.fixed { p.st += y; } p }));
    out.rects.extend(tmp.rects.into_iter().map(|mut r| { r.y += y; r.z = wrap(r.z); if r.st.is_nan() { r.st = pin; } else if !a.fixed { r.st += y; } r }));
}

/// Row flex container: sizes items (basis/width/content, grow, shrink), wraps into lines, then justifies and aligns.
/// Column flex container: items stack with `gap` and their own margins; `align-items` places them across.
/// shortcut: no main-axis sizing (grow/shrink/justify need a container height, which is only a minimum here)
fn flex_col(sp: &FlexSpec, left: f32, right: f32, y0: f32, sc: f32, f: &mut Fonts, out: &mut Out) -> f32 {
    let avail = (right - left).max(1.0);
    let gap = sp.gap * sc;
    let mut y = y0;
    for (k, it) in sp.items.iter().enumerate() {
        let (_, mx) = measure(&it.items, sc, f);
        let inset = box_inset(&it.items, sc);
        let al = if it.align != 0 { it.align } else { sp.align };
        let w = match it.width { Some(wd) => resolve(wd, avail, sc) + inset, None if al == 0 => avail, None => mx + inset }.clamp(1.0, avail);
        let off = if it.auto_l && it.auto_r { (avail - w) / 2.0 } else if it.auto_l { avail - w } else { match al { 2 => (avail - w) / 2.0, 3 => avail - w, _ => 0.0 } };
        let (lead, trail) = edge_gaps(&it.items, sc);
        let end = block(&it.items, left + off, left + off + w, y + lead, sc, f, out);
        y = end + trail + if k + 1 < sp.items.len() { gap } else { 0.0 };
    }
    y
}

/// Grid container: columns from `grid-template-columns` (fr, px, %, repeat, auto-fill), items flow row by row and may span columns.
/// shortcut: rows are as tall as their tallest item; no explicit rows, areas, named lines or dense packing
fn grid_layout(sp: &GridSpec, left: f32, right: f32, y0: f32, sc: f32, f: &mut Fonts, out: &mut Out) -> f32 {
    let avail = (right - left).max(1.0);
    let (cg, rg) = (sp.col_gap * sc, sp.row_gap * sc);
    let mut tracks = sp.tracks.clone();
    if let Some(minw) = sp.auto_min { tracks = vec![Track::Fr(1.0); (((avail + cg) / (minw * sc + cg)).floor() as usize).clamp(1, 24)]; }
    if tracks.is_empty() { tracks.push(Track::Fr(1.0)); }
    let n = tracks.len();
    let fixed: f32 = tracks.iter().map(|t| match t { Track::Px(p) => p * sc, Track::Pct(p) => p / 100.0 * avail, Track::Fr(_) => 0.0 }).sum();
    let frs: f32 = tracks.iter().map(|t| if let Track::Fr(k) = t { *k } else { 0.0 }).sum();
    let free = (avail - fixed - cg * (n as f32 - 1.0)).max(0.0);
    let widths: Vec<f32> = tracks.iter().map(|t| match t { Track::Px(p) => p * sc, Track::Pct(p) => p / 100.0 * avail, Track::Fr(k) => if frs > 0.0 { free * k / frs } else { 0.0 } }).collect();
    let mut rows: Vec<Vec<(usize, usize, usize)>> = vec![vec![]];
    let mut col = 0;
    for (i, it) in sp.items.iter().enumerate() {
        let span = it.span.clamp(1, n);
        if col + span > n { rows.push(vec![]); col = 0; }
        rows.last_mut().unwrap().push((i, col, span));
        col += span;
        if col >= n { rows.push(vec![]); col = 0; }
    }
    rows.retain(|r| !r.is_empty());
    let mut y = y0;
    for (ri, row) in rows.iter().enumerate() {
        let (mut cells, mut rh) = (vec![], 0f32);
        for &(i, col, span) in row {
            let it = &sp.items[i];
            let x = left + widths[..col].iter().sum::<f32>() + cg * col as f32;
            let w = widths[col..col + span].iter().sum::<f32>() + cg * (span as f32 - 1.0);
            let (lead, trail) = edge_gaps(&it.items, sc);
            let mut tmp = Out::new(out.pw);
            let end = block(&it.items, x, x + w, y + lead, sc, f, &mut tmp);
            rh = rh.max(end - y + trail);
            cells.push(tmp);
        }
        for tmp in cells { out.placed.extend(tmp.placed); out.rects.extend(tmp.rects); }
        y += rh + if ri + 1 < rows.len() { rg } else { 0.0 };
    }
    y
}

fn flex(sp: &FlexSpec, left: f32, right: f32, y0: f32, sc: f32, f: &mut Fonts, out: &mut Out) -> f32 {
    if sp.col { return flex_col(sp, left, right, y0, sc, f, out); }
    let avail = (right - left).max(1.0);
    let gap = sp.gap * sc;
    let m: Vec<(f32, f32)> = sp.items.iter().map(|it| {
        let (mn, mx) = measure(&it.items, sc, f);
        let inset = box_inset(&it.items, sc);
        let mut base = match (it.basis, it.width) { (Some(b), _) => resolve(b, avail, sc) + inset, (None, Some(w)) => resolve(w, avail, sc) + inset, _ => mx + inset };
        if let Some(mw) = it.max_width { base = base.min(resolve(mw, avail, sc) + inset); }
        let min = (mn + inset).min(base);
        (base, min)
    }).collect();
    let mut lines: Vec<Vec<usize>> = vec![];
    let (mut cur, mut sum) = (vec![], 0f32);
    for (i, (base, _)) in m.iter().enumerate() {
        if sp.wrap && !cur.is_empty() && sum + gap + base > avail { lines.push(std::mem::take(&mut cur)); sum = 0.0; }
        sum += if cur.is_empty() { 0.0 } else { gap } + base;
        cur.push(i);
    }
    if !cur.is_empty() { lines.push(cur); }
    let mut y = y0;
    for (li, line) in lines.iter().enumerate() {
        let n = line.len() as f32;
        let mut w: Vec<f32> = line.iter().map(|&i| m[i].0).collect();
        let free = avail - w.iter().sum::<f32>() - gap * (n - 1.0);
        if free > 0.0 {
            let tg: f32 = line.iter().map(|&i| sp.items[i].grow).sum();
            if tg > 0.0 { for (k, &i) in line.iter().enumerate() { w[k] += free * sp.items[i].grow / tg; } }
        } else if free < 0.0 {
            let sw: f32 = line.iter().map(|&i| sp.items[i].shrink * m[i].0).sum();
            if sw > 0.0 { for (k, &i) in line.iter().enumerate() { w[k] = (m[i].0 + free * sp.items[i].shrink * m[i].0 / sw).max(m[i].1); } }
        }
        let free = (avail - w.iter().sum::<f32>() - gap * (n - 1.0)).max(0.0);
        let autos: f32 = line.iter().map(|&i| sp.items[i].auto_l as u8 as f32 + sp.items[i].auto_r as u8 as f32).sum();
        let (mut start, mut between) = (0.0, 0.0);
        if autos == 0.0 {
            match sp.justify {
                1 => start = free / 2.0,
                2 => start = free,
                3 if n > 1.0 => between = free / (n - 1.0),
                4 => { between = free / n; start = between / 2.0; }
                5 => { between = free / (n + 1.0); start = between; }
                _ => {}
            }
        }
        let mut x = left + start;
        let mut cells = vec![];
        let mut line_h = 0f32;
        for (k, &i) in line.iter().enumerate() {
            let it = &sp.items[i];
            if autos > 0.0 && it.auto_l { x += free / autos; }
            let mut tmp = Out::new(out.pw);
            let h = block(&it.items, x, x + w[k], y, sc, f, &mut tmp) - y;
            line_h = line_h.max(h);
            cells.push((tmp, h, if it.align != 0 { it.align } else { sp.align }));
            x += w[k] + gap + between + if autos > 0.0 && it.auto_r { free / autos } else { 0.0 };
        }
        for (mut tmp, h, al) in cells {
            let dy = match al { 2 => (line_h - h) / 2.0, 3 => line_h - h, _ => 0.0 };
            for p in &mut tmp.placed { p.base += dy; }
            for r in &mut tmp.rects { r.y += dy; }
            out.placed.extend(tmp.placed);
            out.rects.extend(tmp.rects);
        }
        y += line_h + if li + 1 < lines.len() { gap } else { 0.0 };
    }
    y
}

/// Start column of every cell (cells covered by a rowspan from an earlier row are skipped) and the column count.
fn grid(t: &Table) -> (usize, Vec<Vec<usize>>) {
    let (mut busy, mut n, mut starts) = (Vec::<usize>::new(), 0, vec![]);
    for row in &t.rows {
        let (mut col, mut rs) = (0, vec![]);
        for cell in &row.cells {
            while busy.get(col).is_some_and(|&b| b > 0) { col += 1; }
            let span = if cell.colspan >= 1000 { 1 } else { cell.colspan.max(1) };
            if busy.len() < col + span { busy.resize(col + span, 0); }
            for b in &mut busy[col..col + span] { *b = cell.rowspan.max(1); }
            rs.push(col);
            col += span;
            n = n.max(col);
        }
        for b in &mut busy { *b = b.saturating_sub(1); }
        starts.push(rs);
    }
    (n, starts)
}

/// Per-column (min, max) widths including cell padding.
fn col_metrics(t: &Table, sc: f32, f: &mut Fonts) -> (Vec<f32>, Vec<f32>) {
    let (n, starts) = grid(t);
    let (mut cmin, mut cmax) = (vec![0f32; n], vec![0f32; n]);
    let mut spans = vec![];
    for (r, row) in t.rows.iter().enumerate() {
        for (k, cell) in row.cells.iter().enumerate() {
            let col = starts[r][k];
            if col >= n { continue; }
            let span = cell.colspan.min(n - col).max(1);
            let (mn, mx) = measure(&cell.items, sc, f);
            let padw = (cell.pad[1] + cell.pad[3]) * sc;
            let (mut mn, mut mx) = (mn + padw, mx + padw);
            if cell.nowrap { mn = mx; }
            if let Some(Len::Px(p)) = cell.width { mx = mn.max(p * sc + padw); }
            if span == 1 { cmin[col] = cmin[col].max(mn); cmax[col] = cmax[col].max(mx); } else { spans.push((col, span, mn, mx)); }
        }
    }
    for (col, span, mn, mx) in spans {
        for (v, need) in [(&mut cmin, mn), (&mut cmax, mx)] {
            let cur: f32 = v[col..col + span].iter().sum();
            if need > cur { let add = (need - cur) / span as f32; for c in &mut v[col..col + span] { *c += add; } }
        }
    }
    for i in 0..n { cmax[i] = cmax[i].max(cmin[i]); }
    (cmin, cmax)
}

fn table(t: &Table, left: f32, right: f32, y0: f32, sc: f32, f: &mut Fonts, out: &mut Out) -> f32 {
    let avail = right - left;
    let (cmin, cmax) = col_metrics(t, sc, f);
    let n = cmin.len();
    if n == 0 { return y0; }
    let sp = t.spacing * sc;
    let total_sp = sp * (n as f32 + 1.0);
    let (smin, smax) = (cmin.iter().sum::<f32>(), cmax.iter().sum::<f32>());
    let table_w = match t.width { Some(w) => resolve(w, avail, sc).min(avail), None => (smax + total_sp).min(avail) }.max(1.0);
    let space = (table_w - total_sp).max(0.0);
    let widths: Vec<f32> = if space >= smax {
        let extra = space - smax;
        cmax.iter().map(|m| m + if smax > 0.0 { extra * m / smax } else { extra / n as f32 }).collect()
    } else if space <= smin {
        cmin.clone()
    } else {
        let k = (space - smin) / (smax - smin);
        (0..n).map(|i| cmin[i] + (cmax[i] - cmin[i]) * k).collect()
    };
    let used = widths.iter().sum::<f32>() + total_sp;
    let tx = left + match t.align { 1 => ((avail - used) / 2.0).max(0.0), 2 => (avail - used).max(0.0), _ => 0.0 };
    let bg_pos = out.rects.len();
    let (_, starts) = grid(t);
    // pass 1: lay every cell out at the top of its row (y = 0) and measure; rowspan cells only stretch the last row they cover
    struct C<'a> { cell: &'a crate::render::Cell, tmp: Out, row: usize, cx0: f32, cw: f32, h: f32, rs: usize }
    let (mut cells, mut row_h) = (vec![], vec![0f32; t.rows.len()]);
    for (r, row) in t.rows.iter().enumerate() {
        for (k, cell) in row.cells.iter().enumerate() {
            let col = starts[r][k];
            if col >= n { continue; }
            let span = cell.colspan.min(n - col).max(1);
            let cw = widths[col..col + span].iter().sum::<f32>() + sp * (span as f32 - 1.0);
            let cx0 = tx + sp + widths[..col].iter().sum::<f32>() + sp * col as f32;
            let [pt, pr, pb, pl] = cell.pad.map(|p| p * sc);
            let mut tmp = Out::new(out.pw);
            let h = block(&cell.items, cx0 + pl, cx0 + cw - pr, pt, sc, f, &mut tmp) + pb;
            let rs = cell.rowspan.clamp(1, t.rows.len() - r);
            if rs == 1 { row_h[r] = row_h[r].max(h); }
            cells.push(C { cell, tmp, row: r, cx0, cw, h, rs });
        }
    }
    for c in cells.iter().filter(|c| c.rs > 1) {
        let last = c.row + c.rs - 1;
        let have = row_h[c.row..=last].iter().sum::<f32>() + sp * (c.rs as f32 - 1.0);
        if c.h > have { row_h[last] += c.h - have; }
    }
    let mut tops = vec![];
    let mut y = y0 + sp;
    for h in &row_h { tops.push(y); y += h + sp; }
    for (r, row) in t.rows.iter().enumerate() {
        if let Some(color) = row.bg { out.rects.push(Rect { x: tx + sp, y: tops[r], w: used - 2.0 * sp, h: row_h[r], color, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN }); }
    }
    for mut c in cells {
        let (top, full) = (tops[c.row], row_h[c.row..c.row + c.rs].iter().sum::<f32>() + sp * (c.rs as f32 - 1.0));
        if let Some(color) = c.cell.bg { out.rects.push(Rect { x: c.cx0, y: top, w: c.cw, h: full, color, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN }); }
        if t.border > 0.0 { outline(&mut out.rects, c.cx0, top, c.cw, full, (t.border * sc).round().max(1.0)); }
        let dy = top + match c.cell.valign { 1 => (full - c.h) / 2.0, 2 => full - c.h, _ => 0.0 };
        for p in &mut c.tmp.placed { p.base += dy; }
        for r in &mut c.tmp.rects { r.y += dy; }
        out.rects.extend(c.tmp.rects);
        out.placed.extend(c.tmp.placed);
    }
    if let Some(color) = t.bg { out.rects.insert(bg_pos, Rect { x: tx, y: y0, w: used, h: y - y0, color, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN }); }
    if t.border > 0.0 { outline(&mut out.rects, tx, y0, used, y - y0, (t.border * sc).round().max(1.0)); }
    y
}

fn outline(rects: &mut Vec<Rect>, x: f32, y: f32, w: f32, h: f32, b: f32) {
    let color = 0x888888;
    rects.push(Rect { x, y, w, h: b, color, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN });
    rects.push(Rect { x, y: y + h - b, w, h: b, color, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN });
    rects.push(Rect { x, y, w: b, h, color, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN });
    rects.push(Rect { x: x + w - b, y, w: b, h, color, r: 0.0, ring: 0.0, node: 0, z: 0, a: 255, grad: None, pic: None, st: f32::NAN, lim: f32::NAN, grp: 0, scroll: f32::NAN });
}
