//! Compact built-in icon subset used when the `full-icons` feature is off.
//!
//! Contains only the icons used by Raptim and CPUI's built-in widgets, with the exact same
//! 24 × 24 stroke geometry and pixel-grid placement algorithm as `cpui-icons 0.4.0`.

/// The side length of the grid the icons are drawn on.
pub const GRID: f32 = 24.0;

/// The stroke width, in grid units.
pub const STROKE_WIDTH: f32 = 2.0;

/// The most shapes an icon has.
const MAX_SHAPES: usize = 40;

/// One stroke of an icon, in grid units: x to the right, y downwards.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// A straight line.
    Line {
        /// The start point.
        from: (f32, f32),
        /// The end point.
        to: (f32, f32),
    },
    /// A full circle.
    Circle {
        /// The center.
        center: (f32, f32),
        /// The radius.
        radius: f32,
    },
    /// A circular arc from `start` to `end`, in degrees clockwise from the positive x axis.
    Arc {
        /// The center.
        center: (f32, f32),
        /// The radius.
        radius: f32,
        /// The start angle, in degrees.
        start: f32,
        /// The end angle, in degrees.
        end: f32,
    },
}

/// Where and how large to draw an icon for its straight lines to fall on whole physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Placement {
    /// The side to draw the icon's square at, in physical pixels.
    pub side: f32,
    /// How far to move the icon's top left corner from where it is, in physical pixels.
    pub offset: (f32, f32),
}

/// A group of related icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Category {
    /// Arrows, chevrons and directions.
    Arrows,
    /// Common commands: add, close, copy, search, settings.
    Actions,
    /// Status and feedback: success, information, warning, error.
    Status,
    /// Files and folders.
    Files,
    /// Devices, hardware and connectivity.
    Devices,
    /// Code and development tools.
    Development,
    /// Maps, places and navigation.
    Places,
    /// Time and dates.
    Time,
    /// Weather and nature.
    Nature,
    /// Shapes and symbols.
    Symbols,
}

macro_rules! subset_icons {
    ($($name:ident { $doc:literal, $category:ident })*) => {
        /// The name of a built-in icon (compact subset; enable `full-icons` for all 313 icons).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[non_exhaustive]
        pub enum IconName {
            $(#[doc = $doc] $name,)*
        }

        impl IconName {
            /// All icons in this build, in alphabetical order.
            pub const ALL: &'static [IconName] = &[$(IconName::$name,)*];

            /// The icon's name, as written in code.
            pub const fn name(self) -> &'static str {
                match self {
                    $(IconName::$name => stringify!($name),)*
                }
            }

            /// The category the icon belongs to.
            pub const fn category(self) -> Category {
                match self {
                    $(IconName::$name => Category::$category,)*
                }
            }
        }
    };
}

subset_icons! {
    Alert { "An exclamation mark in a circle: alert.", Status }
    ArrowDown { "An arrow pointing down.", Arrows }
    ArrowUp { "An arrow pointing up.", Arrows }
    Calendar { "A calendar.", Time }
    Check { "A check mark.", Actions }
    ChevronDown { "A chevron pointing down.", Arrows }
    ChevronLeft { "A chevron pointing left.", Arrows }
    ChevronRight { "A chevron pointing right.", Arrows }
    Close { "A cross: close.", Actions }
    Copy { "Copy.", Actions }
    Error { "A cross in a circle: error.", Status }
    ExternalLink { "Open externally.", Actions }
    Eye { "An eye: show.", Actions }
    EyeOff { "A struck-out eye: hide.", Actions }
    File { "A file.", Files }
    Folder { "A folder.", Files }
    FolderOpen { "An open folder with its front tipped forward.", Files }
    FolderPlus { "A folder with a plus sign: new folder.", Files }
    Folders { "A stack of folders.", Files }
    Globe { "A globe: web.", Places }
    Info { "An i in a circle: information.", Status }
    Keyboard { "A keyboard: shortcuts.", Devices }
    Minus { "A minus sign.", Actions }
    More { "Three dots: more.", Actions }
    Move { "Arrows in four directions: move.", Arrows }
    Pin { "A pushpin: pin.", Actions }
    Plus { "A plus sign.", Actions }
    PlusCircle { "A plus in a circle: add.", Actions }
    Refresh { "Refresh.", Arrows }
    Rocket { "A rocket: launch or deploy.", Development }
    Search { "A magnifier: search.", Actions }
    Settings { "Two sliders with knobs: settings.", Actions }
    Sparkle { "Two four-pointed stars: generate.", Nature }
    Star { "A star.", Symbols }
    Success { "A check mark in a circle: success.", Status }
    Terminal { "A prompt in a box: terminal.", Devices }
    Warning { "An exclamation mark in a triangle: warning.", Status }
}

/// The strokes of an icon, returned by [`IconName::shapes`].
#[derive(Debug, Clone, Copy)]
pub struct Shapes(&'static [Shape]);

impl core::ops::Deref for Shapes {
    type Target = [Shape];

    fn deref(&self) -> &[Shape] {
        self.0
    }
}

impl<'a> IntoIterator for &'a Shapes {
    type Item = &'a Shape;
    type IntoIter = core::slice::Iter<'a, Shape>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl IconName {
    /// The icon's strokes.
    pub fn shapes(self) -> Shapes {
        let at = self as usize;
        Shapes(&TABLE.0[usize::from(TABLE.1[at])..usize::from(TABLE.1[at + 1])])
    }

    /// Returns where and how large to draw the icon so its straight lines fall on whole pixels.
    #[must_use]
    pub fn placement(self, side: f32, width: f32) -> Placement {
        let (size, offset) = fit(&self.shapes(), side, width);
        Placement {
            side: size * side,
            offset,
        }
    }
}

const TOTAL: usize = {
    let (mut total, mut at) = (0, 0);
    while at < IconName::ALL.len() {
        let mut shapes = Drawing::EMPTY;
        draw(IconName::ALL[at], &mut shapes);
        total += shapes.len;
        at += 1;
    }
    assert!(total <= u16::MAX as usize);
    total
};

static TABLE: ([Shape; TOTAL], [u16; IconName::ALL.len() + 1]) = {
    let mut all = [Drawing::EMPTY.items[0]; TOTAL];
    let mut starts = [0; IconName::ALL.len() + 1];
    let (mut total, mut at) = (0, 0);
    while at < IconName::ALL.len() {
        assert!(IconName::ALL[at] as usize == at);
        let mut shapes = Drawing::EMPTY;
        draw(IconName::ALL[at], &mut shapes);
        let mut shape = 0;
        while shape < shapes.len {
            all[total + shape] = shapes.items[shape];
            shape += 1;
        }
        total += shapes.len;
        at += 1;
        starts[at] = total as u16;
    }
    (all, starts)
};

struct Drawing {
    items: [Shape; MAX_SHAPES],
    len: usize,
}

impl Drawing {
    const EMPTY: Drawing = Drawing {
        items: [Shape::Line {
            from: (0.0, 0.0),
            to: (0.0, 0.0),
        }; MAX_SHAPES],
        len: 0,
    };

    const fn push(&mut self, shape: Shape) {
        assert!(self.len < MAX_SHAPES, "too many shapes in an icon");
        self.items[self.len] = shape;
        self.len += 1;
    }

    const fn line(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.push(Shape::Line { from, to });
    }

    const fn path(&mut self, points: &[(f32, f32)]) {
        let mut at = 1;
        while at < points.len() {
            self.line(points[at - 1], points[at]);
            at += 1;
        }
    }

    const fn circle(&mut self, center: (f32, f32), radius: f32) {
        self.push(Shape::Circle { center, radius });
    }

    const fn arc(&mut self, center: (f32, f32), radius: f32, start: f32, end: f32) {
        self.push(Shape::Arc {
            center,
            radius,
            start,
            end,
        });
    }

    const fn page(&mut self) {
        self.arc((9.375, 7.5), 4.5, 180.0, 270.0);
        self.path(&[(9.375, 3.0), (14.85, 3.0), (19.125, 7.275), (19.125, 16.5)]);
        self.arc((14.625, 16.5), 4.5, 0.0, 90.0);
        self.line((14.625, 21.0), (9.375, 21.0));
        self.arc((9.375, 16.5), 4.5, 90.0, 180.0);
        self.line((4.875, 16.5), (4.875, 7.5));
        self.arc((19.35, 2.775), 4.5, 90.0, 180.0);
    }
}

const fn draw(name: IconName, s: &mut Drawing) {
    use IconName as I;
    match name {
        I::Alert => {
            s.circle((12.0, 12.0), 9.0);
            s.line((12.0, 7.5), (12.0, 12.818));
            s.circle((12.0, 15.682), 0.205);
        }
        I::ArrowDown => {
            s.line((12.0, 5.0), (12.0, 19.0));
            s.path(&[(6.0, 13.0), (12.0, 19.0), (18.0, 13.0)]);
        }
        I::ArrowUp => {
            s.line((12.0, 19.0), (12.0, 5.0));
            s.path(&[(6.0, 11.0), (12.0, 5.0), (18.0, 11.0)]);
        }
        I::Calendar => {
            s.line((6.0, 5.25), (18.0, 5.25));
            s.arc((18.0, 8.25), 3.0, 270.0, 360.0);
            s.line((21.0, 8.25), (21.0, 18.0));
            s.arc((18.0, 18.0), 3.0, 0.0, 90.0);
            s.line((18.0, 21.0), (6.0, 21.0));
            s.arc((6.0, 18.0), 3.0, 90.0, 180.0);
            s.line((3.0, 18.0), (3.0, 8.25));
            s.arc((6.0, 8.25), 3.0, 180.0, 270.0);
            s.line((3.0, 10.5), (21.0, 10.5));
            s.line((7.5, 3.0), (7.5, 7.5));
            s.line((16.5, 3.0), (16.5, 7.5));
        }
        I::Check => {
            s.path(&[(5.0, 12.0), (9.9, 16.55), (19.0, 7.1)]);
        }
        I::ChevronDown => s.path(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        I::ChevronLeft => s.path(&[(15.0, 6.0), (9.0, 12.0), (15.0, 18.0)]),
        I::ChevronRight => s.path(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)]),
        I::Close => {
            s.line((6.0, 6.0), (18.0, 18.0));
            s.line((18.0, 6.0), (6.0, 18.0));
        }
        I::Copy => {
            s.line((10.826, 8.478), (18.652, 8.478));
            s.arc((18.652, 10.826), 2.348, 270.0, 360.0);
            s.line((21.0, 10.826), (21.0, 18.652));
            s.arc((18.652, 18.652), 2.348, 0.0, 90.0);
            s.line((18.652, 21.0), (10.826, 21.0));
            s.arc((10.826, 18.652), 2.348, 90.0, 180.0);
            s.line((8.478, 18.652), (8.478, 10.826));
            s.arc((10.826, 10.826), 2.348, 180.0, 270.0);
            s.line((3.0, 15.522), (3.0, 5.348));
            s.arc((5.348, 5.348), 2.348, 180.0, 270.0);
            s.line((5.348, 3.0), (15.522, 3.0));
        }
        I::Error => {
            s.circle((12.0, 12.0), 9.0);
            s.line((9.0, 9.0), (15.0, 15.0));
            s.line((15.0, 9.0), (9.0, 15.0));
        }
        I::ExternalLink => {
            s.line((12.0, 5.0), (6.0, 5.0));
            s.arc((6.0, 7.0), 2.0, 180.0, 270.0);
            s.line((4.0, 7.0), (4.0, 17.0));
            s.arc((6.0, 17.0), 2.0, 90.0, 180.0);
            s.line((6.0, 19.0), (16.0, 19.0));
            s.arc((16.0, 17.0), 2.0, 0.0, 90.0);
            s.line((18.0, 17.0), (18.0, 12.0));
            s.line((10.0, 13.0), (20.0, 3.0));
            s.path(&[(14.0, 3.0), (20.0, 3.0), (20.0, 9.0)]);
        }
        I::Eye => {
            s.arc((12.0, 16.8), 10.2, 208.072, 331.928);
            s.arc((12.0, 7.2), 10.2, 28.072, 151.928);
            s.circle((12.0, 12.0), 2.4);
        }
        I::EyeOff => {
            s.arc((12.0, 15.69), 10.19, 201.23, 338.77);
            s.arc((12.0, 8.31), 10.19, 21.23, 158.77);
            s.circle((12.0, 12.0), 3.0);
            s.line((4.0, 4.0), (20.0, 20.0));
        }
        I::File => s.page(),
        I::Folder => {
            s.line((3.75, 16.05), (3.75, 7.95));
            s.arc((6.15, 7.95), 2.4, 180.0, 270.0);
            s.path(&[(6.15, 5.55), (9.75, 5.55), (11.55, 7.95), (17.85, 7.95)]);
            s.arc((17.85, 10.35), 2.4, 270.0, 360.0);
            s.line((20.25, 10.35), (20.25, 16.05));
            s.arc((17.85, 16.05), 2.4, 0.0, 90.0);
            s.line((17.85, 18.45), (6.15, 18.45));
            s.arc((6.15, 16.05), 2.4, 90.0, 180.0);
        }
        I::FolderOpen => {
            s.line((3.75, 16.05), (3.75, 7.95));
            s.arc((6.15, 7.95), 2.4, 180.0, 270.0);
            s.path(&[(6.15, 5.55), (9.75, 5.55), (11.55, 7.95), (17.85, 7.95)]);
            s.arc((17.85, 10.35), 2.4, 270.0, 360.0);
            s.line((20.25, 10.35), (20.25, 11.55));
            s.path(&[(7.05, 11.55), (20.55, 11.55), (17.85, 18.45), (6.15, 18.45)]);
            s.arc((6.15, 16.05), 2.4, 90.0, 180.0);
            s.line((7.05, 11.55), (4.23, 17.55));
        }
        I::FolderPlus => {
            s.arc((5.077, 6.462), 2.077, 180.0, 270.0);
            s.path(&[
                (5.077, 4.385),
                (9.231, 4.385),
                (12.0, 7.154),
                (18.923, 7.154),
            ]);
            s.arc((18.923, 9.231), 2.077, 270.0, 360.0);
            s.line((21.0, 9.231), (21.0, 17.538));
            s.arc((18.923, 17.538), 2.077, 0.0, 90.0);
            s.line((18.923, 19.615), (5.077, 19.615));
            s.arc((5.077, 17.538), 2.077, 90.0, 180.0);
            s.line((3.0, 17.538), (3.0, 6.462));
            s.line((8.885, 13.385), (15.115, 13.385));
            s.line((12.0, 10.269), (12.0, 16.5));
        }
        I::Folders => {
            s.line((6.15, 10.95), (17.85, 10.95));
            s.arc((17.85, 13.35), 2.4, 270.0, 360.0);
            s.line((20.25, 13.35), (20.25, 16.05));
            s.arc((17.85, 16.05), 2.4, 0.0, 90.0);
            s.line((17.85, 18.45), (6.15, 18.45));
            s.arc((6.15, 16.05), 2.4, 90.0, 180.0);
            s.line((3.75, 16.05), (3.75, 13.35));
            s.arc((6.15, 13.35), 2.4, 180.0, 270.0);
            s.line((6.15, 7.95), (17.85, 7.95));
            s.line((8.55, 5.55), (15.45, 5.55));
        }
        I::Globe => {
            s.circle((12.0, 12.0), 9.0);
            s.arc((3.492, 12.0), 12.385, 313.39, 406.61);
            s.arc((20.508, 12.0), 12.385, 133.39, 226.61);
            s.line((3.0, 12.0), (21.0, 12.0));
        }
        I::Info => {
            s.circle((12.0, 12.0), 9.0);
            s.line((12.0, 11.182), (12.0, 16.5));
            s.circle((12.0, 8.318), 0.205);
        }
        I::Keyboard => {
            s.line((6.0, 5.4), (18.0, 5.4));
            s.arc((18.0, 8.4), 3.0, 270.0, 360.0);
            s.line((21.0, 8.4), (21.0, 15.6));
            s.arc((18.0, 15.6), 3.0, 0.0, 90.0);
            s.line((18.0, 18.6), (6.0, 18.6));
            s.arc((6.0, 15.6), 3.0, 90.0, 180.0);
            s.line((3.0, 15.6), (3.0, 8.4));
            s.arc((6.0, 8.4), 3.0, 180.0, 270.0);
            s.line((6.45, 8.85), (6.75, 8.85));
            s.line((6.45, 9.15), (6.75, 9.15));
            s.line((10.05, 8.85), (10.35, 8.85));
            s.line((10.05, 9.15), (10.35, 9.15));
            s.line((13.65, 8.85), (13.95, 8.85));
            s.line((13.65, 9.15), (13.95, 9.15));
            s.line((17.25, 8.85), (17.55, 8.85));
            s.line((17.25, 9.15), (17.55, 9.15));
            s.line((6.45, 11.85), (6.75, 11.85));
            s.line((6.45, 12.15), (6.75, 12.15));
            s.line((10.05, 11.85), (10.35, 11.85));
            s.line((10.05, 12.15), (10.35, 12.15));
            s.line((13.65, 11.85), (13.95, 11.85));
            s.line((13.65, 12.15), (13.95, 12.15));
            s.line((17.25, 11.85), (17.55, 11.85));
            s.line((17.25, 12.15), (17.55, 12.15));
            s.line((8.4, 15.6), (15.6, 15.6));
        }
        I::Minus => s.line((5.0, 12.0), (19.0, 12.0)),
        I::More => {
            s.circle((5.0, 12.0), 0.01);
            s.circle((12.0, 12.0), 0.01);
            s.circle((19.0, 12.0), 0.01);
        }
        I::Move => {
            s.line((12.0, 3.0), (12.0, 21.0));
            s.line((3.0, 12.0), (21.0, 12.0));
            s.path(&[(9.0, 6.0), (12.0, 3.0), (15.0, 6.0)]);
            s.path(&[(9.0, 18.0), (12.0, 21.0), (15.0, 18.0)]);
            s.path(&[(6.0, 9.0), (3.0, 12.0), (6.0, 15.0)]);
            s.path(&[(18.0, 9.0), (21.0, 12.0), (18.0, 15.0)]);
        }
        I::Pin => {
            s.line((8.0, 3.0), (16.0, 3.0));
            s.path(&[
                (9.5, 3.0),
                (9.5, 9.0),
                (6.0, 14.0),
                (18.0, 14.0),
                (14.5, 9.0),
                (14.5, 3.0),
            ]);
            s.line((12.0, 14.0), (12.0, 21.0));
        }
        I::Plus => {
            s.line((12.0, 5.0), (12.0, 19.0));
            s.line((5.0, 12.0), (19.0, 12.0));
        }
        I::PlusCircle => {
            s.circle((12.0, 12.0), 9.0);
            s.line((12.0, 8.0), (12.0, 16.0));
            s.line((8.0, 12.0), (16.0, 12.0));
        }
        I::Refresh => {
            s.arc((12.0, 12.0), 8.0, 0.0, 315.0);
            s.path(&[(17.657, 6.343), (20.0, 8.4), (20.0, 4.036)]);
            s.line((20.0, 8.4), (15.636, 8.4));
        }
        I::Rocket => {
            s.arc((18.66, 12.97), 9.0, 225.0, 278.13);
            s.arc((11.03, 5.34), 9.0, 351.87, 405.0);
            s.line((12.3, 6.61), (7.21, 11.7));
            s.line((17.39, 11.7), (12.3, 16.79));
            s.line((7.21, 11.7), (12.3, 16.79));
            s.path(&[(10.18, 8.73), (5.09, 8.73), (2.54, 11.28), (6.78, 12.12)]);
            s.path(&[
                (15.27, 13.82),
                (15.27, 18.91),
                (12.72, 21.46),
                (11.88, 17.22),
            ]);
            s.circle((14.85, 9.15), 1.8);
            s.line((7.63, 16.37), (4.66, 19.34));
        }
        I::Search => {
            s.circle((10.652, 10.652), 6.402);
            s.line((15.853, 15.853), (19.75, 19.75));
        }
        I::Settings => {
            s.line((3.0, 7.846), (6.462, 7.846));
            s.circle((9.231, 7.846), 2.769);
            s.line((12.0, 7.846), (21.0, 7.846));
            s.line((3.0, 16.154), (12.692, 16.154));
            s.circle((15.462, 16.154), 2.769);
            s.line((18.231, 16.154), (21.0, 16.154));
        }
        I::Sparkle => {
            s.arc((18.231, 5.769), 7.615, 90.0, 180.0);
            s.arc((3.0, 5.769), 7.615, 0.0, 90.0);
            s.arc((3.0, 21.0), 7.615, 270.0, 360.0);
            s.arc((18.231, 21.0), 7.615, 180.0, 270.0);
            s.arc((21.0, 3.0), 3.462, 90.0, 180.0);
            s.arc((14.077, 3.0), 3.462, 0.0, 90.0);
            s.arc((14.077, 9.923), 3.462, 270.0, 360.0);
            s.arc((21.0, 9.923), 3.462, 180.0, 270.0);
        }
        I::Star => s.path(&[
            (12.0, 3.3),
            (14.35, 9.56),
            (21.04, 9.86),
            (15.8, 14.04),
            (17.58, 20.49),
            (12.0, 16.8),
            (6.42, 20.49),
            (8.2, 14.04),
            (2.96, 9.86),
            (9.65, 9.56),
            (12.0, 3.3),
        ]),
        I::Success => {
            s.circle((12.0, 12.0), 9.0);
            s.path(&[(7.909, 12.409), (10.773, 15.273), (16.091, 9.136)]);
        }
        I::Terminal => {
            s.line((6.724, 4.552), (17.276, 4.552));
            s.arc((17.276, 8.276), 3.724, 270.0, 360.0);
            s.line((21.0, 8.276), (21.0, 15.724));
            s.arc((17.276, 15.724), 3.724, 0.0, 90.0);
            s.line((17.276, 19.448), (6.724, 19.448));
            s.arc((6.724, 15.724), 3.724, 90.0, 180.0);
            s.line((3.0, 15.724), (3.0, 8.276));
            s.arc((6.724, 8.276), 3.724, 180.0, 270.0);
            s.path(&[(7.345, 8.897), (10.448, 12.0), (7.345, 15.103)]);
            s.line((12.31, 15.103), (16.655, 15.103));
        }
        I::Warning => {
            s.path(&[(12.0, 3.818), (21.0, 19.364), (3.0, 19.364), (12.0, 3.818)]);
            s.line((12.0, 9.545), (12.0, 13.636));
            s.circle((12.0, 16.909), 0.205);
        }
    }
}

const SIZES: &[f32] = &[1.0, 0.99, 1.01, 0.98, 1.02];

type Stem = (f32, f32);

#[derive(Clone, Copy)]
struct Stems {
    items: [Stem; MAX_SHAPES],
    len: usize,
}

impl Stems {
    fn push(&mut self, stem: Stem) {
        if let Some(slot) = self.items.get_mut(self.len) {
            *slot = stem;
            self.len += 1;
        }
    }

    fn place(&self, unit: f32, width: f32, room: (f32, f32)) -> (f32, f32) {
        let stems = &self.items[..self.len];
        let blur = |at: f32| {
            let part = |edge: f32| (edge - edge.floor()) * (edge.ceil() - edge);
            part(at - width / 2.0) + part(at + width / 2.0)
        };
        let left = |by: f32| -> f32 {
            let each = stems.iter().map(|&(at, length)| length * blur(at * unit + by));
            each.sum()
        };
        let mut best = (0.0f32, left(0.0));
        for &(at, _) in stems {
            for edge in [at * unit - width / 2.0, at * unit + width / 2.0] {
                let by = edge.round() - edge;
                if by < room.0 || by > room.1 {
                    continue;
                }
                let blurred = left(by);
                let nearer = blurred < best.1 + 1e-3 && by.abs() < best.0.abs();
                if blurred < best.1 - 1e-3 || nearer {
                    best = (by, blurred);
                }
            }
        }
        best
    }
}

fn fit(shapes: &Shapes, side: f32, width: f32) -> (f32, (f32, f32)) {
    let none = Stems {
        items: [(0.0, 0.0); MAX_SHAPES],
        len: 0,
    };
    let [mut across, mut down] = [none; 2];
    let mut dots = [none; 2];
    let mut reach = [(f32::MAX, f32::MIN); 2];
    let mut extend = |x: f32, y: f32| {
        for (axis, v) in reach.iter_mut().zip([x, y]) {
            *axis = (axis.0.min(v), axis.1.max(v));
        }
    };
    for shape in shapes {
        match *shape {
            Shape::Line { from, to } => {
                extend(from.0, from.1);
                extend(to.0, to.1);
                if from.0 == to.0 {
                    across.push((from.0, (to.1 - from.1).abs()));
                }
                if from.1 == to.1 {
                    down.push((from.1, (to.0 - from.0).abs()));
                }
            }
            Shape::Circle { center, radius }
                if (width * GRID / side + 2.0 * radius) * side <= 1.5 * GRID =>
            {
                extend(center.0, center.1);
                dots[0].push((center.0, 1.0));
                dots[1].push((center.1, 1.0));
            }
            Shape::Circle { center, radius } | Shape::Arc { center, radius, .. } => {
                extend(center.0 - radius, center.1 - radius);
                extend(center.0 + radius, center.1 + radius);
            }
        }
    }
    let mut widths = [width; 2];
    for ((stems, dots), width) in [&mut across, &mut down]
        .into_iter()
        .zip(dots)
        .zip(&mut widths)
    {
        if stems.len == 0 && dots.len > 0 {
            (*stems, *width) = (dots, 1.0);
        }
    }
    let mut best = (1.0, (0.0, 0.0), f32::MAX);
    for size in SIZES
        .iter()
        .copied()
        .filter(|s| (s - 1.0).abs() * side <= 1.0)
    {
        let unit = size * side / GRID;
        let inset = (1.0 - size) * side / 2.0;
        let place = |stems: &Stems, (from, to): (f32, f32), wide: f32| {
            let mut moved = *stems;
            for stem in &mut moved.items[..moved.len] {
                stem.0 += inset / unit;
            }
            let half = width * GRID / side / 2.0;
            let low = -((from - half) * unit + inset);
            let high = side - ((to + half) * unit + inset);
            moved.place(unit, wide, (low.min(0.0), high.max(0.0)))
        };
        let (x, blur_x) = place(&across, reach[0], widths[0]);
        let (y, blur_y) = place(&down, reach[1], widths[1]);
        if blur_x + blur_y < best.2 * 0.9 {
            best = (size, (x + inset, y + inset), blur_x + blur_y);
        }
    }
    (best.0, best.1)
}
