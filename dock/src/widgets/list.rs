//! Every widget there is. A new one gets its own file and two lines here.
use super::Registry;

#[path = "temperatures.rs"]
mod temperatures;

pub fn all() -> Registry {
    let mut all = Registry::default();
    let _ = all.add(temperatures::ENTRY); // Err only for an id that is there already, then the first one stays
    all
}
