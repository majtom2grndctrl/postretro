//! Lossless `.map` document: every parsed item keeps the byte range it came
//! from, so an edit rewrites only the lines it changes.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ops::Range;

use glam::DVec3;

/// A parsed map plus the exact text it was parsed from.
#[derive(Debug)]
pub(crate) struct Document {
    text: String,
    pub(crate) entities: Vec<Entity>,
}

#[derive(Debug)]
pub(crate) struct Entity {
    /// Keys and values in file order, quotes stripped.
    pub(crate) properties: Vec<(String, String)>,
    pub(crate) brushes: Vec<Brush>,
}

#[derive(Debug)]
pub(crate) struct Brush {
    /// The `// brush N` comment on the line directly above the opening
    /// brace, when there is one.
    pub(crate) label: Option<BrushLabel>,
    /// Whole lines, terminators included: the opening brace through the
    /// closing brace.
    pub(crate) block: Range<usize>,
    pub(crate) faces: Vec<Face>,
}

#[derive(Debug)]
pub(crate) struct BrushLabel {
    /// The whole comment line, terminator included.
    pub(crate) line: Range<usize>,
    /// The digits alone.
    pub(crate) number_span: Range<usize>,
    pub(crate) number: usize,
}

#[derive(Debug)]
pub(crate) struct Face {
    /// The whole line, indentation and terminator included.
    pub(crate) line: Range<usize>,
    pub(crate) points: [DVec3; 3],
    pub(crate) surface: Surface,
}

/// Everything on a face line after its three points. Texels are placed in
/// world space, never relative to the face's points. Valve 220 states the two
/// texture axes here, so equal surfaces on one plane draw identically.
/// Standard does not: the compiler picks the axes from each face's own
/// normal, so equal surfaces draw alike only where both normals pick the same
/// axis (`merge/rule.rs`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Surface {
    /// The texture name, quotes stripped.
    pub(crate) texture: String,
    /// The tokens after the name, in order: axes, offsets, rotation, scales
    /// and any trailing surface fields.
    pub(crate) fields: Vec<SurfaceField>,
}

/// A surface token. Numbers compare by value, so `0`, `-0` and `0.0` agree.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SurfaceField {
    Number(f64),
    Word(String),
}

impl Surface {
    /// Whether the line states its texture axes (Valve 220) rather than
    /// leaving them to the face normal (Standard).
    pub(crate) fn states_axes(&self) -> bool {
        self.fields.first() == Some(&SurfaceField::Word("[".to_string()))
    }
}

/// Why a file is not a map this tool edits.
#[derive(Debug, PartialEq)]
pub(crate) struct ParseError {
    /// 1-based; `None` when the fault is the whole file's.
    pub(crate) line: Option<usize>,
    pub(crate) message: String,
}

impl ParseError {
    fn whole_file(message: &str) -> Self {
        Self {
            line: None,
            message: message.to_string(),
        }
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(formatter, "line {line}: {}", self.message),
            None => formatter.write_str(&self.message),
        }
    }
}

impl Entity {
    /// The value stored under `key`. A key appears once: the parser refuses
    /// an entity that repeats one.
    pub(crate) fn property(&self, key: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    pub(crate) fn classname(&self) -> &str {
        self.property("classname").unwrap_or_default()
    }
}

impl Document {
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn brush_count(&self) -> usize {
        self.entities
            .iter()
            .map(|entity| entity.brushes.len())
            .sum()
    }

    /// Parse a Standard or Valve 220 map. The grammar is the level
    /// compiler's: one item per line, `//` comment lines, blank lines and
    /// indentation ignored, CRLF or LF, and quoted strings with no escapes
    /// (`crates/level-compiler/src/parse/map_source.rs`). Anything else is
    /// an error, because a tool that edits must not guess: so are a file
    /// with no entity, a key repeated in one entity, a byte-order mark and
    /// bare carriage-return line endings.
    pub(crate) fn parse(text: String) -> Result<Self, ParseError> {
        if text.starts_with('\u{feff}') {
            return Err(ParseError {
                line: Some(1),
                message: "the file starts with a byte-order mark; save it as UTF-8 without one"
                    .to_string(),
            });
        }
        if text.contains('\r') && !text.contains('\n') {
            return Err(ParseError::whole_file(
                "the file's lines end in bare carriage returns (classic Mac OS); \
                 convert them to LF or CRLF",
            ));
        }
        let entities = Parser::default().run(&text)?;
        if entities.is_empty() {
            return Err(ParseError::whole_file(
                "the file holds no entity; not a map",
            ));
        }
        Ok(Self { text, entities })
    }
}

#[derive(Default)]
struct Parser {
    entities: Vec<Entity>,
    entity: Option<Entity>,
    brush: Option<Brush>,
    /// A `// brush N` comment waiting for the brace on the next line.
    pending_label: Option<BrushLabel>,
}

impl Parser {
    fn run(mut self, text: &str) -> Result<Vec<Entity>, ParseError> {
        let mut offset = 0;
        let mut lines = text.split_inclusive('\n').enumerate();
        while let Some((index, raw)) = lines.next() {
            let span = offset..offset + raw.len();
            offset = span.end;
            let content = raw.trim();
            let label = self.pending_label.take();

            if content.is_empty() {
                continue;
            }
            if content.starts_with("//") {
                if self.entity.is_some() && self.brush.is_none() {
                    self.pending_label = brush_label(raw, span);
                }
                continue;
            }
            let error = |message: &str| ParseError {
                line: Some(index + 1),
                message: message.to_string(),
            };
            match content {
                "{" if self.entity.is_none() => {
                    self.entity = Some(Entity {
                        properties: Vec::new(),
                        brushes: Vec::new(),
                    });
                }
                "{" if self.brush.is_none() => {
                    self.brush = Some(Brush {
                        label,
                        block: span,
                        faces: Vec::new(),
                    });
                }
                "{" => return Err(error("a brace opens inside a brush")),
                "}" => {
                    if let Some(mut brush) = self.brush.take() {
                        brush.block.end = span.end;
                        if let Some(entity) = self.entity.as_mut() {
                            entity.brushes.push(brush);
                        }
                    } else if let Some(entity) = self.entity.take() {
                        self.entities.push(entity);
                    } else {
                        return Err(error("a closing brace with nothing open"));
                    }
                }
                _ => {
                    if let Some(brush) = self.brush.as_mut() {
                        if !content.starts_with('(') {
                            return Err(error(
                                "expected a brush face; brush primitives and patches \
                                 (Quake 3 and Doom 3 map formats) are not supported",
                            ));
                        }
                        let (points, surface) =
                            parse_face(content).map_err(|message| error(&message))?;
                        brush.faces.push(Face {
                            line: span,
                            points,
                            surface,
                        });
                    } else if let Some(entity) = self.entity.as_mut() {
                        if !content.starts_with('"') {
                            return Err(error("expected a quoted key and value"));
                        }
                        // A value may run over several lines; every quote
                        // toggles, as in the compiler.
                        let mut item = content.to_string();
                        while item.matches('"').count() % 2 == 1 {
                            let Some((_, more)) = lines.next() else {
                                return Err(error("a quoted value never closes"));
                            };
                            offset += more.len();
                            item.push('\n');
                            item.push_str(more.trim_end_matches(['\n', '\r']));
                        }
                        let property = parse_property(&item).map_err(|message| error(&message))?;
                        if entity.property(&property.0).is_some() {
                            // Which value wins is the reader's choice, and
                            // readers differ.
                            return Err(error(&format!(
                                "the key \"{}\" appears twice in one entity",
                                property.0
                            )));
                        }
                        entity.properties.push(property);
                    } else {
                        return Err(error("expected an entity's opening brace"));
                    }
                }
            }
        }
        if self.entity.is_some() {
            return Err(ParseError {
                line: Some(text.lines().count().max(1)),
                message: "the file ends inside an entity".to_string(),
            });
        }
        Ok(self.entities)
    }
}

/// `raw` as a `// brush N` comment, the form TrenchBroom writes.
fn brush_label(raw: &str, span: Range<usize>) -> Option<BrushLabel> {
    const PREFIX: &str = "// brush ";
    let content = raw.trim();
    let digits = content.strip_prefix(PREFIX)?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number = digits.parse().ok()?;
    let start = span.start + raw.find(content)? + PREFIX.len();
    Some(BrushLabel {
        line: span,
        number_span: start..start + digits.len(),
        number,
    })
}

/// `"key" "value"`. An escaped quote would make five or more quotes: the
/// compiler has no escapes and TrenchBroom does, so the two would read the
/// line differently and it is refused.
fn parse_property(item: &str) -> Result<(String, String), String> {
    let parts: Vec<&str> = item.split('"').collect();
    match parts.as_slice() {
        [before, key, between, value, after]
            if before.trim().is_empty()
                && after.trim().is_empty()
                && !between.is_empty()
                && between.trim().is_empty() =>
        {
            Ok((key.to_string(), value.to_string()))
        }
        _ => Err(
            "expected one quoted key and one quoted value; escaped quotes are not supported"
                .to_string(),
        ),
    }
}

/// A face line: three points, a texture name, then the surface fields of
/// either projection dialect.
fn parse_face(content: &str) -> Result<([DVec3; 3], Surface), String> {
    let mut rest = content;
    let mut points = [DVec3::ZERO; 3];
    for point in &mut points {
        rest = rest
            .trim_start()
            .strip_prefix('(')
            .ok_or("expected `(` to open a face point")?;
        let close = rest.find(')').ok_or("a face point never closes")?;
        let coordinates: Vec<f64> = rest[..close]
            .split_whitespace()
            .map(parse_number)
            .collect::<Result<_, _>>()?;
        let [x, y, z] = coordinates[..] else {
            return Err("a face point needs exactly three numbers".to_string());
        };
        *point = DVec3::new(x, y, z);
        rest = &rest[close + 1..];
    }

    rest = rest.trim_start();
    let (texture, rest) = if let Some(quoted) = rest.strip_prefix('"') {
        // TrenchBroom quotes a name that contains a space.
        let close = quoted
            .find('"')
            .ok_or("a quoted texture name never closes")?;
        (&quoted[..close], &quoted[close + 1..])
    } else {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        (&rest[..end], &rest[end..])
    };
    if texture.is_empty() {
        return Err("a face has no texture name".to_string());
    }

    let tokens: Vec<&str> = rest.split_whitespace().collect();
    let numbers_at = |range: Range<usize>| -> Result<(), String> {
        for index in range {
            let token = tokens.get(index).ok_or("a face ends before its scales")?;
            parse_number(token)?;
        }
        Ok(())
    };
    if tokens.first() == Some(&"[") {
        // Valve 220: `[ ux uy uz offset ] [ vx vy vz offset ] rotation su sv`.
        for open in [0, 6] {
            if tokens.get(open) != Some(&"[") || tokens.get(open + 5) != Some(&"]") {
                return Err("expected a `[ x y z offset ]` texture axis".to_string());
            }
            numbers_at(open + 1..open + 5)?;
        }
        numbers_at(12..15)?;
    } else {
        // Standard: `offset_x offset_y rotation su sv`.
        numbers_at(0..5)?;
    }
    // Trailing surface fields (Quake 2 content, flags, value) ride along as
    // further tokens.
    let fields = tokens
        .iter()
        .map(|token| match parse_number(token) {
            Ok(value) => SurfaceField::Number(value),
            Err(_) => SurfaceField::Word(token.to_string()),
        })
        .collect();
    Ok((
        points,
        Surface {
            texture: texture.to_string(),
            fields,
        },
    ))
}

fn parse_number(token: &str) -> Result<f64, String> {
    match token.parse::<f64>() {
        Ok(value) if value.is_finite() => Ok(value),
        _ => Err(format!("`{token}` is not a number")),
    }
}
