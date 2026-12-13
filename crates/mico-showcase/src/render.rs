//! Mesa's surfaceless EGL platform works with a render node or llvmpipe in CI.
use crate::film::Film;
use anyhow::{Result, ensure};
use clap::Parser;
use glow::HasContext;
use std::{
    ffi::{CString, c_char, c_void},
    io::Write,
    sync::Arc,
};

type Handle = *mut c_void;
#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetPlatformDisplay(platform: u32, native: Handle, attrs: *const isize) -> Handle;
    fn eglInitialize(d: Handle, major: *mut i32, minor: *mut i32) -> u32;
    fn eglBindAPI(api: u32) -> u32;
    fn eglChooseConfig(
        d: Handle,
        attrs: *const i32,
        c: *mut Handle,
        n: i32,
        count: *mut i32,
    ) -> u32;
    fn eglCreatePbufferSurface(d: Handle, c: Handle, a: *const i32) -> Handle;
    fn eglCreateContext(d: Handle, c: Handle, share: Handle, a: *const i32) -> Handle;
    fn eglMakeCurrent(d: Handle, a: Handle, b: Handle, ctx: Handle) -> u32;
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
    fn eglTerminate(d: Handle) -> u32;
}

struct Surface(Handle);
impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the painter has been destroyed on this thread.
        unsafe {
            eglMakeCurrent(
                self.0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            eglTerminate(self.0);
        }
    }
}

fn surface(w: i32, h: i32) -> Result<(Surface, egui_glow::Painter)> {
    use std::ptr::{null, null_mut};
    const NONE: i32 = 0x3038;
    // SAFETY: EGL attribute arrays are terminated, outputs are live locals and the
    // current context remains on this thread until after the painter is dropped.
    unsafe {
        let d = eglGetPlatformDisplay(0x31DD, null_mut(), null());
        ensure!(
            !d.is_null() && eglInitialize(d, null_mut(), null_mut()) != 0,
            "surfaceless EGL unavailable"
        );
        let surface = Surface(d);
        ensure!(eglBindAPI(0x30A2) != 0, "OpenGL unavailable");
        let mut cfg = null_mut();
        let mut n = 0;
        // Pbuffer, desktop GL, RGBA8
        let attrs = [
            0x3033, 1, 0x3040, 8, 0x3024, 8, 0x3023, 8, 0x3022, 8, 0x3021, 8, NONE,
        ];
        ensure!(
            eglChooseConfig(d, attrs.as_ptr(), &mut cfg, 1, &mut n) != 0 && n == 1,
            "no RGBA pbuffer"
        );
        let p = eglCreatePbufferSurface(d, cfg, [0x3057, w, 0x3056, h, NONE].as_ptr());
        let ctx = eglCreateContext(d, cfg, null_mut(), null());
        ensure!(
            !p.is_null() && !ctx.is_null() && eglMakeCurrent(d, p, p, ctx) != 0,
            "EGL context failed"
        );
        let gl = glow::Context::from_loader_function(|name| {
            eglGetProcAddress(CString::new(name).unwrap().as_ptr())
        });
        eprintln!("{}: {w}×{h}", gl.get_parameter_string(glow::RENDERER));
        Ok((
            surface,
            egui_glow::Painter::new(Arc::new(gl), "", None, false)?,
        ))
    }
}

#[derive(Parser)]
struct Args {
    scene: String,
    width: u16,
    height: u16,
    #[arg(long)]
    frame: Option<u32>,
    #[arg(long)]
    transparent: bool,
}

pub fn run() -> Result<()> {
    let a = Args::parse();
    let (w, h) = (i32::from(a.width), i32::from(a.height));
    ensure!(w > 0 && h > 0 && w <= 8192 && h <= 8192);
    let size = [w as u32, h as u32];
    let (_surface, mut painter) = surface(w, h)?;
    let ctx = egui::Context::default();
    mico_gui::theme::apply(&ctx);
    let mut film = Film::new(&a.scene);
    let mut bytes = vec![0; (w * h * 4) as usize];
    let mut stdout = std::io::stdout().lock();
    let count = film.seconds * 60;
    ensure!(a.frame.is_none_or(|f| f < count), "frame outside scene");
    for i in 0..a.frame.map_or(count, |f| f + 1) + 2 {
        let frame = i.saturating_sub(2);
        let t = frame as f32 / 60.;
        let width = film.width(t, w < h);
        let scale = w as f32 / width;
        let mut input = egui::RawInput {
            time: Some(i as f64 / 60.),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, h as f32 / scale),
            )),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(scale);
        let mut out = ctx.run_ui(input, |ui| film.draw(ui, t, a.transparent));
        let shapes = ctx.tessellate(out.shapes, out.pixels_per_point);
        painter.clear(size, [0.; 4]);
        painter.paint_and_update_textures(
            size,
            out.pixels_per_point,
            &shapes,
            &mut out.textures_delta,
        );
        if i < 2 || a.frame.is_some_and(|f| f != frame) {
            continue;
        }
        // SAFETY: the bound pbuffer matches size and the slice holds four bytes per pixel.
        unsafe {
            painter.gl().read_pixels(
                0,
                0,
                w,
                h,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut bytes)),
            );
        }
        stdout.write_all(&bytes)?;
    }
    painter.destroy();
    Ok(())
}
