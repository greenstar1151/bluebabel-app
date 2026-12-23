//! The licenses of the software the app contains.
//!
//! `scripts/update-licenses.py` collects them for every platform the app is built for.

use gpui_kit::SharedString;
use serde::Deserialize;

const COLLECTION: &str = include_str!("../packaging/licenses/third-party.json");

/// The software this build of the app contains, sorted by name.
#[derive(Deserialize)]
pub(crate) struct Licenses {
    components: Vec<Component>,
    texts: Vec<SharedString>,
}

#[derive(Deserialize)]
pub(crate) struct Component {
    pub name: SharedString,
    pub version: Option<SharedString>,
    /// An SPDX expression.
    pub license: SharedString,
    /// Where the source code is available.
    pub url: SharedString,
    /// The platforms whose builds contain the component, named as
    /// [`std::env::consts::OS`] names them.
    platforms: Vec<String>,
    /// The positions of the license texts and notices in [`Licenses::texts`].
    texts: Vec<usize>,
}

impl Licenses {
    pub(crate) fn load() -> Self {
        let mut licenses: Self =
            serde_json::from_str(COLLECTION).expect("the embedded collection is valid");
        licenses.components.retain(|component| {
            component
                .platforms
                .iter()
                .any(|platform| platform == std::env::consts::OS)
        });
        licenses
    }

    pub(crate) fn component(&self, index: usize) -> &Component {
        &self.components[index]
    }

    pub(crate) fn texts(&self, component: &Component) -> impl Iterator<Item = &SharedString> {
        component.texts.iter().map(|&text| &self.texts[text])
    }

    /// The positions of the components whose name or license contains `query`.
    pub(crate) fn matching(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        let contains = |text: &SharedString| text.to_lowercase().contains(&query);
        self.components
            .iter()
            .enumerate()
            .filter(|(_, component)| contains(&component.name) || contains(&component.license))
            .map(|(index, _)| index)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Licenses;

    #[test]
    fn every_component_comes_with_the_text_of_its_license() {
        let licenses = Licenses::load();
        assert!(!licenses.components.is_empty());
        for component in &licenses.components {
            assert!(
                licenses.texts(component).any(|text| !text.is_empty()),
                "{}",
                component.name
            );
        }
    }

    #[test]
    fn a_search_finds_names_and_licenses_in_any_case() {
        let licenses = Licenses::load();
        let names = |query| -> Vec<_> {
            licenses
                .matching(query)
                .into_iter()
                .map(|index| licenses.component(index).name.as_str())
                .collect()
        };
        assert_eq!(names("LUCIDE"), ["Lucide"]);
        assert!(names(" isc ").contains(&"Lucide"));
        assert_eq!(names("").len(), licenses.components.len());
        assert!(names("no such component").is_empty());
    }
}
