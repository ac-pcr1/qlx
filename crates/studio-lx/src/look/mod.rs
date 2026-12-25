//! QLX look engine (Rust port of `src/look/`).
//!
//! Parameters, fixture profiles → DMX, CIE xy gamut, show compile (including FX + effects bus),
//! resolve stack (home → base → overlays → FX → bus → manual/programmer → GM → safe),
//! playback commands (fire / overlay / fx / bus / fxgm / buskill / release / back / panic / gm / blackout),
//! and a look HTTP server surface.
//!
//! **Parity rule:** for the FX layer and qlx-engine look runtime, Node (`src/look/`) and Rust
//! (`rust/src/look/`) must stay at parity — including the live effects bus.

pub mod params;
pub mod colour;
pub mod profile;
pub mod quantum;
pub mod show;
pub mod fx;
pub mod bus;
pub mod effects;
pub mod resolve;
pub mod output;
pub mod engine;
pub mod layers;
pub mod program;
pub mod bar;
pub mod edit;
pub mod live;
pub mod server;
pub mod faults;
pub mod triggers;
pub mod osc;
pub mod library_numbers;
pub mod swatch;
pub mod hub;
pub mod access;
pub mod accounts;
pub mod settings;
pub mod files;
pub mod sacn;
pub mod usbdmx;
pub mod rdm;
pub mod rdm_usb;
pub mod rdm_session;
#[cfg(test)]
mod output_usb_tests;
pub mod sacn_monitor;
pub mod capture;
pub mod levels;
pub mod capture_import;
#[cfg(feature = "dev-tools")]
pub mod devnotes;
pub mod player;
pub mod viewer;
pub mod failsim;
pub mod native;
pub mod zipxml;
pub mod import;
pub mod import_station;
pub mod part;
pub mod eos_ascii;
pub mod eos_talent;
pub mod eos_csv;
pub mod ma_xml;
pub mod tsl;
pub mod tls;
pub mod store;
pub mod locations;
pub mod loc_oauth;
pub mod summary;
pub mod inputs;
pub mod deck;
pub mod cli_view;
pub mod companion_export;
pub mod companion_import;
pub mod outputs;
pub mod pair;
pub mod peer;
pub mod pair_health;
pub mod backup;
pub mod runtime_json;
pub mod httpc;
pub mod persist;
pub mod talent;
pub mod kiosk;
pub mod readapi;
pub mod demo_mode;
pub mod demos;
pub mod room;

pub use params::*;
pub use colour::{gamut_of, native_xy, xy_for, xy_to_cct, cct_to_xy, hs_to_xy, xy_to_hs};
pub use profile::{bicolour_split, kelvin_rgb, hsv_rgb, norm_mode, render_fixture, slot_home, Mode, Slot};
pub use show::{load_show, load_show_file, Show, ShowLoad};
pub use fx::{compile_fx, shape_at, FxDef, FxInst};
pub use bus::{apply_bus, compile_recipe, fxgm_level, BusInst, BusRecipe};
pub use resolve::{resolve, resolve_space, home_state, look_target, base_state};
pub use output::{all_frames, space_frames};
pub use engine::LookEngine;
pub use server::{LookServer, LookServerOpts, start_look_server};
pub use triggers::ross_talk_command;
pub use osc::osc_request;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod colour_tests;
#[cfg(test)]
mod fx_tests;
#[cfg(test)]
mod bus_tests;
#[cfg(test)]
mod effects_tests;
pub mod recordings;
#[cfg(test)]
mod recordings_tests;
#[cfg(test)]
mod server_tests;
#[cfg(test)]
mod cli_corpus_tests;
#[cfg(test)]
mod accounts_tests;
#[cfg(test)]
mod show_files_tests;
#[cfg(test)]
mod network_tests;
