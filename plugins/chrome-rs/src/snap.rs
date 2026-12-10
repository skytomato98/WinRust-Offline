//! Local page image and PDF export, shared by the browser's Print command and command-line exports.
use crate::{gfx::{draw_field, draw_image, fill, Fonts}, load, render::Page};
use std::path::Path;

const MAX_H: usize = 8000;
const WIDTH: u32 = 1000;

/// Paints the whole page (no scrolling) into a `w x h` pixel buffer.
pub fn paint(page: &Page, width: u32, fonts: &mut Fonts) -> (usize, usize, Vec<u32>) {
    let (mut placed, mut rects, mut content_h) = crate::layout::layout_vh(&page.items, width as f32, 1.0, 720.0, fonts);
    if content_h < 720.0 && placed.iter().any(|p| p.z >= crate::layout::FIXED_Z) {
        (placed, rects, content_h) = crate::layout::layout_vh(&page.items, width as f32, 1.0, content_h, fonts);
    }
    let (bw, bh) = (width as usize, (content_h.ceil() as usize).clamp(1, MAX_H));
    let mut buf = vec![page.bg; bw * bh];
    let groups = crate::layout::groups(&rects);
    let clip = |grp: u32| groups.get(&grp).map(|g| (g.x as i32, g.y as i32, (g.x + g.w).ceil() as i32, (g.y + g.h).ceil() as i32));
    for (_, rr, pr) in crate::layout::layers(&placed, &rects) {
        for r in &rects[rr.clone()] {
            crate::gfx::set_clip(clip(r.grp).filter(|_| r.scroll.is_nan()));
            crate::gfx::draw_rect(&mut buf, bw, bh, r, 0.0);
            if let Some(pic) = &r.pic { crate::gfx::draw_pic(&mut buf, bw, bh, &page.images[pic.img], r, 0.0); }
        }
        for p in &placed[pr] {
            crate::gfx::set_clip(clip(p.grp));
            if let Some(i) = p.img { draw_image(&mut buf, bw, bh, &page.images[i], p.x, p.base - p.size, p.w, p.size, if p.color == 0 { 255 } else { p.color }); continue; }
            if let Some(i) = p.field { draw_field(&mut buf, bw, bh, fonts, &page.fields[i], None, 1.0, p.x, p.base - p.size, p.w, p.size); continue; }
            crate::gfx::draw_text_ls(&mut buf, bw, bh, fonts, &p.text, p.x, p.base, p.size, p.color, p.face, p.ls);
            if p.ul { fill(&mut buf, bw, p.x as i32, p.base as i32 + 2, p.w as i32, 1, p.color); }
        }
        crate::gfx::set_clip(None);
        for r in rects[rr].iter().filter(|r| r.scroll.is_finite()) { crate::gfx::draw_box_scrollbar(&mut buf, bw, bh, r.x, r.y, r.w, r.h, r.scroll, 0.0, 1.0); }
    }
    (bw, bh, buf)
}

/// A PDF containing the page image split into A4 sheets.
pub fn pdf(buf: &[u32], w: usize, h: usize) -> Vec<u8> {
    const PW: f32 = 595.0;
    const PH: f32 = 842.0;
    let sheet_px = ((PH / PW) * w as f32).floor().max(1.0) as usize;
    let sheets = h.div_ceil(sheet_px).max(1);
    let mut out: Vec<u8> = b"%PDF-1.4\n".to_vec();
    let mut offs: Vec<usize> = vec![];
    let mut obj = |out: &mut Vec<u8>, body: &[u8]| {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offs.len()).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    obj(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: String = (0..sheets).map(|i| format!("{} 0 R ", 3 + i * 3)).collect();
    obj(&mut out, format!("<< /Type /Pages /Count {sheets} /Kids [{kids}] >>").as_bytes());
    for i in 0..sheets {
        let (y0, y1) = (i * sheet_px, ((i + 1) * sheet_px).min(h));
        let rows = y1 - y0;
        let ph = PW * rows as f32 / w as f32;
        let (content, image) = (4 + i * 3, 5 + i * 3);
        obj(&mut out, format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PW} {PH}] /Contents {content} 0 R /Resources << /XObject << /Im0 {image} 0 R >> >> >>").as_bytes());
        let c = format!("q {PW} 0 0 {ph} 0 {} cm /Im0 Do Q", PH - ph);
        obj(&mut out, format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()).as_bytes());
        let raw: Vec<u8> = buf[y0 * w..y1 * w].iter().flat_map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8]).collect();
        let z = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
        let mut body = format!("<< /Type /XObject /Subtype /Image /Width {w} /Height {rows} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n", z.len()).into_bytes();
        body.extend_from_slice(&z);
        body.extend_from_slice(b"\nendstream");
        obj(&mut out, &body);
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offs.len() + 1).as_bytes());
    for o in &offs { out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes()); }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offs.len() + 1).as_bytes());
    out
}

pub fn cli(args: &[String], fonts: &mut Fonts) -> i32 {
    let mut run = || -> Result<(), String> {
        let format = args.first().map(String::as_str).unwrap_or("");
        let usage = "usage: --pdf in.html out.pdf | --snap in.html out.png [width]";
        let (input, output) = (args.get(1).ok_or(usage)?, args.get(2).ok_or(usage)?);
        let width = if format == "--pdf" { 794 } else { args.get(3).and_then(|v| v.parse().ok()).unwrap_or(WIDTH) };
        let html = std::fs::read_to_string(input).map_err(|e| e.to_string())?;
        let (w, h, pixels) = paint(&load::load_offline(&html, "about:blank"), width, fonts);
        if format == "--pdf" {
            std::fs::write(output, pdf(&pixels, w, h)).map_err(|e| e.to_string())?;
        } else if format == "--snap" {
            let rgb: Vec<u8> = pixels.iter().flat_map(|&c| [(c >> 16) as u8, (c >> 8) as u8, c as u8]).collect();
            image::save_buffer(Path::new(output), &rgb, w as u32, h as u32, image::ColorType::Rgb8).map_err(|e| e.to_string())?;
        } else { return Err(usage.into()); }
        println!("{output}: {w}x{h}");
        Ok(())
    };
    match run() { Ok(()) => 0, Err(e) => { eprintln!("error: {e}"); 2 } }
}
