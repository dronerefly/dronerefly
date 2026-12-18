pub mod hint;
pub mod icons;
pub mod widgets;

/// Where the host's bars end, over which the menus raised to hold in the window stop: set by
/// [`crate::Viewer::set_menus_below`]
pub(crate) const MENUS_BELOW: &str = "menus below";
