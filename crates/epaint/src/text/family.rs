use alloc::collections::BTreeMap;

use crate::text::{
    FontFamily, MONO_LINE_SANS_FAMILY,
    face_store::{FaceStore, FontFaceKey},
    font_provider::FontProviders,
};

/// Index of a [`Family`] in `FontsImpl`.
///
/// Cheaper to pass around and look up than a [`FontFamily`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FamilyKey(pub(crate) usize);

/// Tasty patch: not part of upstream.
/// What [`crate::text::TextOptions::legacy_layout`] draws for a character no font has.
pub(super) const LEGACY_MISSING_CHARS: [char; 2] = ['\u{25FB}', '?'];

/// The fallback chain of one [`FontFamily`], and the caches for resolving chars against it.
///
/// This is the only place that decides which face renders a given char:
/// first the fonts the [`FontProviders`] install up front (the configured fonts),
/// then fonts they discover on demand, then the `.notdef` glyph ("tofu") of the primary face.
#[derive(Debug)]
pub(crate) struct Family {
    name: FontFamily,

    /// Faces in priority order: the primary first, then the fallbacks.
    ///
    /// Configured fonts first, then any discovered by the [`FontProviders`].
    chain: Vec<FontFaceKey>,

    /// Tasty patch: not part of upstream.
    /// the face whose line box all faces of this family use.
    /// Only set for [`crate::text::MONO_LINE_SANS_FAMILY`].
    line_box: Option<FontFaceKey>,

    /// Tasty patch: not part of upstream.
    /// the last configured face, when it must not draw what the primary face skips.
    last_resort: Option<FontFaceKey>,

    /// Cache: `char → which face in the fallback chain owns this char`.
    ///
    /// Location-independent (fallback choice depends only on charmap support,
    /// not on variation coordinates).
    face_cache: ahash::HashMap<char, FontFaceKey>,

    /// Lazily calculated: every supported char, and the names of the faces that have it.
    characters: Option<BTreeMap<char, Vec<String>>>,
}

impl Family {
    /// Install the fonts the providers want for `name` up front, in provider order.
    pub fn new(name: &FontFamily, faces: &mut FaceStore, providers: &FontProviders) -> Self {
        // Tasty patch: not part of upstream.
        // see `MONO_LINE_SANS_FAMILY`.
        let mono_line = matches!(name, FontFamily::Name(n) if &**n == MONO_LINE_SANS_FAMILY);
        let configured = if mono_line {
            &FontFamily::Proportional
        } else {
            name
        };
        let mut chain: Vec<FontFaceKey> = Vec::new();
        for insert in providers.fonts_for_family(configured) {
            match faces.install(&insert.name, &insert.data) {
                Ok(key) => {
                    if !chain.contains(&key) {
                        chain.push(key);
                    }
                }
                Err(err) => {
                    panic!("Error parsing {:?} TTF/OTF font file: {err}", insert.name);
                }
            }
        }
        // Tasty patch: not part of upstream.
        // the first mono font gives the line box and is the last resort.
        let mut line_box = None;
        let mut last_resort = None;
        if mono_line
            && let Some(mono) = providers
                .fonts_for_family(&FontFamily::Monospace)
                .into_iter()
                .next()
        {
            match faces.install(&mono.name, &mono.data) {
                Ok(key) => {
                    line_box = Some(key);
                    if !chain.contains(&key) {
                        chain.push(key);
                        last_resort = Some(key);
                    }
                }
                Err(err) => {
                    panic!("Error parsing {:?} TTF/OTF font file: {err}", mono.name);
                }
            }
        }
        if chain.is_empty() {
            if cfg!(feature = "default_fonts") {
                log::error!("No font provider has any font for FontFamily::{name:?}");
            } else {
                log::error!(
                    "No font provider has any font for FontFamily::{name:?}. \
                     No text will be visible. \
                     Enable the `default_fonts` feature of `epaint`/`egui` to bundle fonts, \
                     or install a `FontProvider` of your own."
                );
            }
        }

        Self {
            name: name.clone(),
            chain,
            line_box,
            last_resort,
            face_cache: Default::default(),
            characters: None,
        }
    }

    #[inline]
    pub fn name(&self) -> &FontFamily {
        &self.name
    }

    /// The primary face, if any.
    #[inline]
    pub fn primary(&self) -> Option<FontFaceKey> {
        self.chain.first().copied()
    }

    /// Tasty patch: not part of upstream.
    /// the face whose line box all faces of this family use, if any.
    #[inline]
    pub fn line_box(&self) -> Option<FontFaceKey> {
        self.line_box
    }

    /// Tasty patch: not part of upstream.
    /// whether `key` is the last resort and `c` is in the ranges the primary face skips.
    fn last_resort_skips(&self, key: FontFaceKey, c: char, faces: &FaceStore) -> bool {
        self.last_resort == Some(key)
            && self.primary() != Some(key)
            && self
                .primary()
                .and_then(|primary| faces.get(primary))
                .is_some_and(|primary| primary.skips_char(c))
    }

    /// Find which face in the fallback chain owns `c`.
    ///
    /// Location-independent: fallback choice depends only on charmap support.
    /// Asks the [`FontProviders`] when no face has `c`,
    /// and falls back to the primary face (whose `.notdef` glyph we then render)
    /// when they have no font for it either.
    #[inline]
    pub fn resolve(
        &mut self,
        faces: &mut FaceStore,
        providers: &mut FontProviders,
        c: char,
    ) -> FontFaceKey {
        let mut utf8 = [0_u8; 4];
        let cluster = c.encode_utf8(&mut utf8);
        self.resolve_cluster(faces, providers, cluster)
    }

    /// Like [`Self::resolve`] for the first char of `cluster`,
    /// but lets the [`FontProviders`] see the whole grapheme cluster.
    #[inline]
    pub fn resolve_cluster(
        &mut self,
        faces: &mut FaceStore,
        providers: &mut FontProviders,
        cluster: &str,
    ) -> FontFaceKey {
        let Some(base_char) = cluster.chars().next() else {
            return self.notdef_face();
        };
        if let Some(font_key) = self.face_cache.get(&base_char) {
            return *font_key;
        }
        self.resolve_slow(faces, providers, cluster, base_char)
    }

    #[cold]
    fn resolve_slow(
        &mut self,
        faces: &mut FaceStore,
        providers: &mut FontProviders,
        cluster: &str,
        c: char,
    ) -> FontFaceKey {
        let font_key = self
            // All the installed fonts, i.e. the configured ones
            // and then the ones we have already discovered…
            .find_face_for_char(c, faces)
            // …and if none of them has the char, ask the providers for a new font:
            .or_else(|| self.discover(faces, providers, cluster))
            // No font has the char, so we will render the `.notdef` glyph ("tofu"):
            .unwrap_or_else(|| {
                log::debug!(
                    "No font for {c:?} (U+{:04X}) in {:?}: rendering the tofu glyph instead",
                    c as u32,
                    self.name
                );
                // Tasty patch: not part of upstream.
                // epaint 0.31 drew one of these characters instead.
                let legacy = self
                    .primary()
                    .and_then(|primary| faces.get(primary))
                    .is_some_and(|primary| primary.legacy_layout());
                LEGACY_MISSING_CHARS
                    .into_iter()
                    .filter(|_| legacy)
                    .find_map(|square| self.find_face_for_char(square, faces))
                    .unwrap_or_else(|| self.notdef_face())
            });
        self.face_cache.insert(c, font_key);
        font_key
    }

    /// The face whose `.notdef` glyph ("tofu") we render for chars no face has.
    #[inline]
    fn notdef_face(&self) -> FontFaceKey {
        self.primary().unwrap_or(FontFaceKey::INVALID)
    }

    /// Ask the providers for a new font with the first char of `cluster`, and append it to the chain.
    fn discover(
        &mut self,
        faces: &mut FaceStore,
        providers: &mut FontProviders,
        cluster: &str,
    ) -> Option<FontFaceKey> {
        let key = providers.discover(faces, &self.name, cluster)?;
        if !self.chain.contains(&key) {
            self.chain.push(key);
            self.characters = None;
        }
        Some(key)
    }

    /// The first face in the whole chain whose charmap supports `c`.
    fn find_face_for_char(&self, c: char, faces: &mut FaceStore) -> Option<FontFaceKey> {
        self.chain.iter().copied().find(|&key| {
            // Tasty patch: not part of upstream.
            // the last resort of `MONO_LINE_SANS_FAMILY` skips what the primary face skips.
            !self.last_resort_skips(key, c, faces)
                && faces
                    .get_mut(key)
                    .is_some_and(|face| face.glyph_id_resolution(c).is_some())
        })
    }

    /// The names of the faces in the fallback chain, in priority order.
    pub fn face_names(&self, faces: &FaceStore) -> Vec<String> {
        self.chain
            .iter()
            .filter_map(|key| faces.get(*key))
            .map(|face| face.name().to_owned())
            .collect()
    }

    /// All supported characters, and in which faces they are available.
    pub fn characters(&mut self, faces: &FaceStore) -> &BTreeMap<char, Vec<String>> {
        // Tasty patch: not part of upstream.
        // ranges the last resort does not draw, see `Self::last_resort_skips`.
        let last_resort = self.last_resort;
        let primary = self.primary().and_then(|key| faces.get(key));
        self.characters.get_or_insert_with(|| {
            let mut characters: BTreeMap<char, Vec<String>> = Default::default();
            for key in &self.chain {
                let Some(face) = faces.get(*key) else {
                    continue;
                };
                for chr in face.characters() {
                    if last_resort == Some(*key) && primary.is_some_and(|p| p.skips_char(chr)) {
                        continue;
                    }
                    characters
                        .entry(chr)
                        .or_default()
                        .push(face.name().to_owned());
                }
            }
            characters
        })
    }
}
