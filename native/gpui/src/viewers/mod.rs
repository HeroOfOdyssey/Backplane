//! Viewer pages that are not the plot canvas: 3D / Mech (the hub's `solid` frames, on the GPU or else a CPU rasterizer, drawn as one image and
//! redrawn only on input) and the Browser tab (WebRTC during motion with adaptive JPEG snapshots). Each page is a gpui entity
//! (`Entity<SolidPage>`, `Entity<BrowserPage>`): screens::viewer hosts them with `.child(entity.clone())` next to `plot_page`.
pub mod ae_theme;
pub mod board_style;
pub mod boards;
pub mod browser;
pub(crate) mod editor_stream;
pub(crate) mod video;
pub mod stream_policy;
pub mod stream_controls;
pub mod browser_tools;
pub mod browser_menu;
mod frame_menu;
pub mod chrome;
pub mod cef_focus;
#[cfg(feature = "cef")]
pub mod cef;
#[cfg(feature = "cef")]
pub mod cef_page;
pub mod demo;
pub mod downloads;
pub mod layers;
pub mod native_child;
pub mod studio;
pub mod kicad_lifecycle;
pub mod kicad_pane;
pub mod solidcraft_pane;
pub mod raster;
pub mod solid;
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub mod solid_gpu;
