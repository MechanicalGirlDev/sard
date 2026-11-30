//! GUI module
//!
//! Provides UI rendering capabilities including text and 2D primitives.
//!
//! [`PrimitiveRenderer`] and [`TextRenderer`] are window-independent and available
//! whenever the `gui` feature is on. The immediate-mode [`Gui`] and [`Ui`] widget
//! layer additionally requires the `window` feature for its input events.

pub mod primitive;
pub mod style;
pub mod text;

#[cfg(feature = "window")]
mod builder;
#[cfg(feature = "window")]
mod containers;
#[cfg(feature = "window")]
mod dock;
#[cfg(feature = "window")]
mod frame;
#[cfg(feature = "window")]
mod menu;
#[cfg(feature = "window")]
mod modal;
#[cfg(feature = "window")]
mod plot;
#[cfg(feature = "window")]
mod scroll;
#[cfg(feature = "window")]
mod text_edit;
#[cfg(feature = "window")]
mod tree_drag;
#[cfg(feature = "window")]
mod types;
#[cfg(feature = "window")]
mod widgets;

#[cfg(all(test, feature = "window"))]
mod tests;

#[cfg(all(test, feature = "window"))]
mod editing_tests;
#[cfg(all(test, feature = "window"))]
mod interaction_tests;
#[cfg(all(test, feature = "window"))]
mod menu_heading_tests;
#[cfg(all(test, feature = "window"))]
mod modal_tests;
#[cfg(all(test, feature = "window"))]
mod render_tests;
#[cfg(all(test, feature = "window"))]
mod visual_tests;

pub use primitive::PrimitiveRenderer;
pub use style::{
    Color, Palette, Radii, Style, linear_to_srgb, over, srgb, srgb_to_linear, with_alpha,
};
pub use text::{TextBuilder, TextRenderer, TextStyle};

#[cfg(feature = "window")]
pub use builder::Ui;
#[cfg(feature = "window")]
pub use containers::{TreeResponse, modal, paint_chevron};
#[cfg(feature = "window")]
pub use dock::{DockNode, DockPanels, DockResponse, DockTabStyle, DockTree, DropTarget, Side};
#[cfg(feature = "window")]
pub use frame::{Gui, LAYER_BASE, LAYER_POPUP, LAYERS};
#[cfg(feature = "window")]
pub use menu::Menu;
#[cfg(feature = "window")]
pub use modal::{ModalDismissal, ModalPolicy};
#[cfg(feature = "window")]
pub use plot::{Plot, Series};
#[cfg(feature = "window")]
pub use scroll::{ScrollRegion, ScrollRegions, ScrollState};
#[cfg(feature = "window")]
pub use tree_drag::{TreeDrag, TreeDrop, TreeDropPosition};
#[cfg(feature = "window")]
pub use types::{Align, Dir, Id, Rect, Response, Sense};
#[cfg(feature = "window")]
pub use widgets::{ButtonKind, ButtonStyle, Range, TextResponse};
