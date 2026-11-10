//! Project data model. Everything here is plain data that serializes to `.mvproj` JSON.
//!
//! The main track is a list of [`Scene`]s that play back to back (magnetic):
//! a scene has no start time of its own, only a duration, so there are never gaps.

use serde::{Deserialize, Serialize};

use crate::template::Template;

pub type MediaId = u32;
pub type SceneId = u32;

pub const PROJECT_VERSION: u32 = 1;
pub const MIN_SCENE_MS: u64 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    pub const BLACK: Rgba = Rgba(0, 0, 0, 255);
    pub const WHITE: Rgba = Rgba(255, 255, 255, 255);
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Shown behind cells and in the gaps between them.
    pub background: Rgba,
    /// Gap between cells of a multi-cell frame, as a fraction of the shorter output side.
    pub cell_gap: f32,
    /// Corner rounding of cells, as a fraction of the cell's shorter side (0 – 0.5).
    pub cell_radius: f32,
    /// Duration used for newly added scenes.
    pub default_scene_ms: u64,
    /// Transition given to newly added scenes.
    pub default_transition: Transition,
    /// Motion given to pictures newly put into cells.
    pub default_motion: Motion,
    /// How far automatic zoom/pan moves, as a fraction of the cell (0.0 – 0.5).
    pub motion_amount: f32,
    /// Colour look for every scene that doesn't set its own.
    pub look: Look,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            width: 1920,
            height: 1080,
            fps: 30,
            background: Rgba::BLACK,
            cell_gap: 0.0,
            cell_radius: 0.0,
            default_scene_ms: 3000,
            default_transition: Transition { kind: TransitionKind::Crossfade, duration_ms: 400 },
            default_motion: Motion::Auto,
            motion_amount: 0.08,
            look: Look::default(),
        }
    }
}

/// Common output frame sizes offered when creating a project.
pub const ASPECT_PRESETS: &[(&str, u32, u32)] =
    &[("16:9 가로", 1920, 1080), ("9:16 세로", 1080, 1920), ("1:1 정사각", 1080, 1080), ("4:5 세로", 1080, 1350), ("4:3 가로", 1440, 1080)];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    Image,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Media {
    pub id: MediaId,
    pub name: String,
    /// Absolute while editing; stored relative to the project file when possible.
    pub path: String,
    pub kind: MediaKind,
    /// Known duration for audio, filled in when the file is probed.
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Filter {
    #[default]
    None,
    Mono,
    Vintage,
    Warm,
    Cool,
    Vivid,
    Faded,
    Film,
}

impl Filter {
    pub const ALL: [Filter; 8] =
        [Filter::None, Filter::Mono, Filter::Vintage, Filter::Warm, Filter::Cool, Filter::Vivid, Filter::Faded, Filter::Film];

    pub fn label(self) -> &'static str {
        match self {
            Filter::None => "원본",
            Filter::Mono => "흑백",
            Filter::Vintage => "빈티지",
            Filter::Warm => "따뜻하게",
            Filter::Cool => "차갑게",
            Filter::Vivid => "선명하게",
            Filter::Faded => "바랜 느낌",
            Filter::Film => "필름",
        }
    }
}

/// Colour look: a filter preset plus manual adjustments (each -1 ..= 1, 0 = unchanged).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub filter: Filter,
    /// How strongly the filter applies, 0 – 1.
    pub strength: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    /// Positive = warmer (orange), negative = cooler (blue).
    pub warmth: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look { filter: Filter::None, strength: 1.0, brightness: 0.0, contrast: 0.0, saturation: 0.0, warmth: 0.0 }
    }
}

impl Look {
    pub fn is_neutral(&self) -> bool {
        (self.filter == Filter::None || self.strength <= 0.0)
            && [self.brightness, self.contrast, self.saturation, self.warmth].iter().all(|v| v.abs() < 1e-4)
    }
}

/// A framing of a picture inside its cell: extra zoom and pan.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
}

impl Default for View {
    fn default() -> Self {
        View { zoom: 1.0, pan_x: 0.0, pan_y: 0.0 }
    }
}

/// How text (or an overlay) enters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TextAnim {
    #[default]
    None,
    Fade,
    Pop,
    Rise,
    Typewriter,
}

impl TextAnim {
    pub const ALL: [TextAnim; 5] = [TextAnim::None, TextAnim::Fade, TextAnim::Pop, TextAnim::Rise, TextAnim::Typewriter];

    pub fn label(self) -> &'static str {
        match self {
            TextAnim::None => "없음",
            TextAnim::Fade => "서서히",
            TextAnim::Pop => "톡 튀어나오기",
            TextAnim::Rise => "아래에서 떠오르기",
            TextAnim::Typewriter => "타자기",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Fit {
    /// Fill the cell and crop the overflow (default: "frame" is always full).
    #[default]
    Cover,
    /// Show the whole picture, letterboxed.
    Contain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Motion {
    None,
    /// Picks a gentle zoom or pan per scene so consecutive scenes differ.
    #[default]
    Auto,
    ZoomIn,
    ZoomOut,
    PanLeft,
    PanRight,
    PanUp,
    PanDown,
    /// From the cell's `start_view` to its `end_view` (keyframes).
    Custom,
}

impl Motion {
    pub const ALL: [Motion; 9] = [
        Motion::None,
        Motion::Auto,
        Motion::ZoomIn,
        Motion::ZoomOut,
        Motion::PanLeft,
        Motion::PanRight,
        Motion::PanUp,
        Motion::PanDown,
        Motion::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Motion::None => "없음",
            Motion::Auto => "자동",
            Motion::ZoomIn => "확대",
            Motion::ZoomOut => "축소",
            Motion::PanLeft => "왼쪽으로",
            Motion::PanRight => "오른쪽으로",
            Motion::PanUp => "위로",
            Motion::PanDown => "아래로",
            Motion::Custom => "직접 지정 (시작→끝)",
        }
    }

    /// Resolves `Auto` into a concrete motion, deterministic per scene/cell.
    pub fn resolve(self, scene_index: usize, cell_index: usize) -> Motion {
        if self != Motion::Auto {
            return self;
        }
        const CYCLE: [Motion; 4] = [Motion::ZoomIn, Motion::PanRight, Motion::ZoomOut, Motion::PanLeft];
        CYCLE[(scene_index + cell_index) % CYCLE.len()]
    }
}

/// One picture placed in one cell of a frame template.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cell {
    pub media: Option<MediaId>,
    pub fit: Fit,
    /// Extra zoom on top of the fit, 1.0 = none.
    pub zoom: f32,
    /// Which part of an overflowing picture is shown, -1.0 ..= 1.0 per axis (0 = centre).
    pub pan_x: f32,
    pub pan_y: f32,
    pub motion: Motion,
    /// Quarter turns clockwise (0 – 3), for pictures saved sideways.
    pub rotate: u8,
    /// Keyframes for [`Motion::Custom`].
    pub start_view: View,
    pub end_view: View,
}

impl Default for Cell {
    fn default() -> Self {
        Cell {
            media: None,
            fit: Fit::Cover,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            motion: Motion::Auto,
            rotate: 0,
            start_view: View::default(),
            end_view: View { zoom: 1.15, ..View::default() },
        }
    }
}

impl Cell {
    pub fn with_media(media: MediaId) -> Self {
        Cell { media: Some(media), ..Cell::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TransitionKind {
    #[default]
    None,
    Crossfade,
    FadeBlack,
    SlideLeft,
    SlideUp,
}

impl TransitionKind {
    pub const ALL: [TransitionKind; 5] =
        [TransitionKind::None, TransitionKind::Crossfade, TransitionKind::FadeBlack, TransitionKind::SlideLeft, TransitionKind::SlideUp];

    pub fn label(self) -> &'static str {
        match self {
            TransitionKind::None => "없음 (컷)",
            TransitionKind::Crossfade => "디졸브",
            TransitionKind::FadeBlack => "검은 화면 경유",
            TransitionKind::SlideLeft => "왼쪽으로 밀기",
            TransitionKind::SlideUp => "위로 밀기",
        }
    }
}

/// Transition into a scene from the previous one. It plays during the first
/// `duration_ms` of the scene, so it never changes the total length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Transition {
    pub kind: TransitionKind,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub id: SceneId,
    pub duration_ms: u64,
    pub template: Template,
    /// Position of the main divider for templates that have one (0.1 – 0.9).
    #[serde(default = "half")]
    pub ratio: f32,
    /// One entry per template cell; missing entries render as empty.
    pub cells: Vec<Cell>,
    #[serde(default)]
    pub transition: Transition,
    /// Colour look for this scene only; `None` uses the project look.
    #[serde(default)]
    pub look: Option<Look>,
}

fn half() -> f32 {
    0.5
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioTrack {
    pub media: MediaId,
    /// Where playback starts inside the source file.
    pub source_start_ms: u64,
    /// Where the music starts on the timeline.
    pub timeline_start_ms: u64,
    /// Optional cut-off length; `None` plays to the end of the file.
    pub length_ms: Option<u64>,
    pub volume: f32,
    /// Fade-out applied at the end of the video.
    pub fade_out_ms: u64,
    /// Fade-in at the start of the music.
    pub fade_in_ms: u64,
    /// The pieces of the file that play, back to back, after parts were cut out.
    /// Empty: one piece from `source_start_ms` for `length_ms` (or to the end).
    pub parts: Vec<AudioPart>,
}

impl Default for AudioTrack {
    fn default() -> Self {
        AudioTrack {
            media: 0,
            source_start_ms: 0,
            timeline_start_ms: 0,
            length_ms: None,
            volume: 1.0,
            fade_out_ms: 1500,
            fade_in_ms: 0,
            parts: Vec::new(),
        }
    }
}

/// A kept stretch of the music file, in file time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioPart {
    pub start_ms: u64,
    pub end_ms: u64,
}

impl AudioPart {
    pub fn len(&self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyric {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubtitleStyle {
    pub enabled: bool,
    /// Font size as a fraction of the output height.
    pub size: f32,
    pub color: Rgba,
    pub outline: Rgba,
    /// Outline width as a fraction of the font size.
    pub outline_width: f32,
    /// Distance of the last line's baseline from the bottom, as a fraction of height.
    pub bottom: f32,
    /// Horizontal centre of the lines, as a fraction of the width.
    pub center_x: f32,
    /// Optional box behind the text.
    pub box_color: Option<Rgba>,
    pub bold: bool,
    /// A font file to use instead of the bundled Nanum Gothic.
    pub font: Option<String>,
    /// How each line enters.
    pub anim: TextAnim,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        SubtitleStyle {
            enabled: true,
            size: 0.055,
            color: Rgba::WHITE,
            outline: Rgba::BLACK,
            outline_width: 0.14,
            bottom: 0.08,
            center_x: 0.5,
            box_color: None,
            bold: true,
            font: None,
            anim: TextAnim::None,
        }
    }
}

/// A picture placed over the scenes for a time range, independent of the
/// scene track: a transparent PNG character, sticker or logo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overlay {
    pub id: u32,
    pub media: MediaId,
    pub start_ms: u64,
    pub end_ms: u64,
    /// Horizontal centre, as a fraction of the frame width.
    pub x: f32,
    /// Bottom ("feet") position, as a fraction of the frame height.
    pub y: f32,
    /// Height as a fraction of the frame height.
    pub size: f32,
    pub flip: bool,
    /// Hop to the beat (uses the project BPM, 120 if none is set).
    pub bounce: bool,
    /// Hop height as a fraction of the overlay height.
    pub bounce_strength: f32,
    pub fade_ms: u64,
    /// Text instead of a picture (a title or credit); `size` is then the font
    /// size and `y` the baseline, both as fractions of the frame height.
    pub text: Option<String>,
    pub color: Rgba,
    /// Clockwise rotation in degrees.
    pub rotation: f32,
    /// How it enters (Fade uses `fade_ms`).
    pub anim: TextAnim,
}

impl Default for Overlay {
    fn default() -> Self {
        Overlay {
            id: 0,
            media: 0,
            start_ms: 0,
            end_ms: 4000,
            x: 0.5,
            y: 0.95,
            size: 0.6,
            flip: false,
            bounce: true,
            bounce_strength: 0.08,
            fade_ms: 200,
            text: None,
            color: Rgba::WHITE,
            rotation: 0.0,
            anim: TextAnim::Fade,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Beat {
    pub bpm: f32,
    /// Time of a beat: on the timeline, or inside the music file when `in_file`.
    pub offset_ms: u64,
    /// The offset is a time in the music file, so the beats follow the music when
    /// it is moved, trimmed or has parts cut out (see `Project::beat_times`).
    #[serde(default)]
    pub in_file: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub version: u32,
    pub settings: Settings,
    pub media: Vec<Media>,
    pub scenes: Vec<Scene>,
    pub audio: Option<AudioTrack>,
    pub lyrics: Vec<Lyric>,
    pub subtitle: SubtitleStyle,
    pub beat: Option<Beat>,
    /// Pictures shown over the scenes; later entries are drawn on top.
    pub overlays: Vec<Overlay>,
    pub next_id: u32,
    /// Photos waiting to be placed (the mobile app's photo tray), in the order they
    /// arrived: pictures of the project no cell uses. Not drawn. `None` in projects
    /// from before the tray; see [`Project::init_photo_tray`].
    pub photo_tray: Option<Vec<MediaId>>,
}

impl Default for Project {
    fn default() -> Self {
        Project {
            version: PROJECT_VERSION,
            settings: Settings::default(),
            media: Vec::new(),
            scenes: Vec::new(),
            audio: None,
            lyrics: Vec::new(),
            subtitle: SubtitleStyle::default(),
            beat: None,
            overlays: Vec::new(),
            next_id: 1,
            photo_tray: None,
        }
    }
}

impl Project {
    pub fn new(width: u32, height: u32) -> Self {
        let mut p = Project::default();
        p.settings.width = width;
        p.settings.height = height;
        p
    }

    pub fn alloc_id(&mut self) -> u32 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    pub fn media(&self, id: MediaId) -> Option<&Media> {
        self.media.iter().find(|m| m.id == id)
    }

    pub fn scene_index(&self, id: SceneId) -> Option<usize> {
        self.scenes.iter().position(|s| s.id == id)
    }
}
