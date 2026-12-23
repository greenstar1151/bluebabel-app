//! The interface's typeface, included in the app so that every computer shows the same one.

use std::borrow::Cow;
use std::io::{self, Write};

use gpui_kit::*;

/// Pretendard 1.3.9 in each [`TextWeight`](bluebabel_ui::TextWeight). The files hold every
/// character of the typeface, because a device name can contain any of them, and are the ones
/// its project releases: the license does not let a changed file keep the name.
const PRETENDARD: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/Pretendard-Regular.otf"),
    include_bytes!("../assets/fonts/Pretendard-Medium.otf"),
    include_bytes!("../assets/fonts/Pretendard-SemiBold.otf"),
];

/// Adds the typeface to the ones GPUI finds by name. It has to run before a window shows
/// text, because GPUI remembers what it found.
pub(crate) fn init(cx: &App) {
    let fonts = PRETENDARD.map(Cow::Borrowed).to_vec();
    // GPUI falls back to an installed font, so the app remains usable.
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        let _ = writeln!(io::stderr(), "cannot load the app's fonts: {error:#}");
    }
}

#[cfg(test)]
mod tests {
    use bluebabel_ui::TextWeight;
    use bluebabel_ui::tokens::Tokens;
    use ttf_parser::{Face, name_id};

    use super::PRETENDARD;

    #[test]
    fn the_typeface_of_the_theme_is_included_in_every_weight() {
        let included = PRETENDARD.map(|file| {
            let face = Face::parse(file, 0).unwrap();
            let family = face
                .names()
                .into_iter()
                .find(|name| name.name_id == name_id::TYPOGRAPHIC_FAMILY)
                .and_then(|name| name.to_string())
                .unwrap();
            (family, face.weight().to_number())
        });
        let family = Tokens::DEFAULT.typography.family;
        let weights = [
            TextWeight::Regular,
            TextWeight::Medium,
            TextWeight::Semibold,
        ];
        assert_eq!(
            included,
            weights.map(|weight| (family.to_owned(), weight.value()))
        );
    }
}
