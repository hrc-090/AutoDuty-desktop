//! Keep native fonts first. A minimal desktop can have no generic sans-serif
//! family at all, in which case Slint's software renderer requires a fallback.
use crate::grid::err;
use autoduty_core::Result;
use slint::fontique_012::{fontique::*, set_shared_collection};
use std::sync::Arc;

fn with_fallback(mut collection: Collection) -> Result<Collection> {
    let data = include_bytes!("../fonts/AutoDutyFallback.otf") as &'static [u8];
    let fonts = collection.register_fonts(Blob::new(Arc::new(data)), None);
    let id = fonts.first().ok_or("无法加载内置字体")?.0;
    for family in [
        GenericFamily::SansSerif,
        GenericFamily::SystemUi,
        GenericFamily::UiSansSerif,
    ] {
        collection.append_generic_families(family, [id].into_iter());
    }
    collection.append_fallbacks(
        FallbackKey::new(Script::from_bytes(*b"Hani"), None),
        [id].into_iter(),
    );
    Ok(collection)
}

pub fn install() -> Result<()> {
    // Let Slint honor explicit font overrides when supplied by the user.
    if std::env::var_os("SLINT_DEFAULT_FONT").is_some()
        || std::env::var_os("SLINT_FONT_PATH").is_some()
    {
        return Ok(());
    }
    let fonts = Collection::new(CollectionOptions {
        shared: true,
        system_fonts: true,
    });
    set_shared_collection(with_fallback(fonts)?).map_err(err)
}

#[test]
fn fallback_works_without_any_system_fonts() {
    let fonts = Collection::new(CollectionOptions {
        shared: true,
        system_fonts: false,
    });
    let mut fonts = with_fallback(fonts).unwrap();
    let id = fonts.family_id("AutoDuty Fallback").unwrap();
    assert!(
        fonts
            .generic_families(GenericFamily::SansSerif)
            .any(|family| family == id)
    );
    let mut cache = SourceCache::default();
    let mut query = fonts.query(&mut cache);
    query.set_families([QueryFamily::Generic(GenericFamily::SansSerif)]);
    let mut matched = false;
    query.matches_with(|_| {
        matched = true;
        QueryStatus::Stop
    });
    assert!(matched);
}
