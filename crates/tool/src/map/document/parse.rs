//! Reading a map's text into its tree, every byte kept.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ops::Range;

use glam::DVec3;

use super::{
    Block, Body, Brush, Document, Entity, Face, Label, Node, NodeId, ParseError, Part, Shared,
    Surface, SurfaceField,
};

impl Document {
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
        let mut parser = Parser::default();
        let entities = parser.run(&text)?;
        let trailing = std::mem::take(&mut parser.pending);
        if entities.is_empty() {
            return Err(ParseError::whole_file(
                "the file holds no entity; not a map",
            ));
        }
        let crlf = text.matches("\r\n").count();
        Ok(Self {
            entities,
            trailing,
            newline: line_ending(&text),
            mixed_endings: crlf > 0 && crlf < text.matches('\n').count(),
            next_id: parser.next_id,
        })
    }
}

/// The line ending most of `text`'s lines take, the first line's on a tie:
/// one stray CRLF line does not turn a LF file's new text to CRLF.
pub(super) fn line_ending(text: &str) -> &'static str {
    let lines = text.matches('\n').count();
    let crlf = text.matches("\r\n").count();
    let first_crlf = text
        .find('\n')
        .is_some_and(|end| text[..end].ends_with('\r'));
    match (crlf * 2).cmp(&lines) {
        std::cmp::Ordering::Greater => "\r\n",
        std::cmp::Ordering::Equal if first_crlf => "\r\n",
        _ => "\n",
    }
}

/// A node being read: what stands before it, and its content so far.
struct Open<T> {
    id: NodeId,
    lead: String,
    label: Option<Label>,
    content: T,
}

#[derive(Default)]
struct Parser {
    entities: Vec<Entity>,
    entity: Option<Open<Body>>,
    brush: Option<Open<Block>>,
    /// Lines read since the last node: they lead the next one.
    pending: String,
    next_id: u32,
}

impl Parser {
    fn id(&mut self) -> NodeId {
        self.next_id += 1;
        NodeId(self.next_id - 1)
    }

    fn run(&mut self, text: &str) -> Result<Vec<Entity>, ParseError> {
        let mut lines = text.split_inclusive('\n').enumerate();
        while let Some((index, raw)) = lines.next() {
            let content = raw.trim();
            if content.is_empty() || content.starts_with("//") {
                self.pending.push_str(raw);
                continue;
            }
            let error = |message: &str| ParseError {
                line: Some(index + 1),
                message: message.to_string(),
            };
            match content {
                "{" if self.entity.is_none() => {
                    let (lead, label) = split_label(std::mem::take(&mut self.pending), "entity");
                    let id = self.id();
                    self.entity = Some(Open {
                        id,
                        lead,
                        label,
                        content: Body {
                            properties: Vec::new(),
                            brushes: Vec::new(),
                            property_text: Vec::new(),
                            order: Vec::new(),
                            open: raw.to_string(),
                            tail: String::new(),
                            close: String::new(),
                        },
                    });
                }
                "{" if self.brush.is_none() => {
                    let (lead, label) = split_label(std::mem::take(&mut self.pending), "brush");
                    let id = self.id();
                    self.brush = Some(Open {
                        id,
                        lead,
                        label,
                        content: Block {
                            faces: Vec::new(),
                            open: raw.to_string(),
                            tail: String::new(),
                            close: String::new(),
                        },
                    });
                }
                "{" => return Err(error("a brace opens inside a brush")),
                "}" => {
                    if let Some(mut brush) = self.brush.take() {
                        brush.content.tail = std::mem::take(&mut self.pending);
                        brush.content.close = raw.to_string();
                        brush.content.faces.shrink_to_fit();
                        if let Some(open) = self.entity.as_mut() {
                            let body = &mut open.content;
                            body.order.push(Part::Brush(body.brushes.len()));
                            body.brushes.push(Brush {
                                id: brush.id,
                                lead: brush.lead,
                                label: brush.label,
                                block: Shared::parsed(brush.content),
                            });
                        }
                    } else if let Some(mut entity) = self.entity.take() {
                        entity.content.tail = std::mem::take(&mut self.pending);
                        entity.content.close = raw.to_string();
                        self.entities.push(Entity {
                            id: entity.id,
                            lead: entity.lead,
                            label: entity.label,
                            body: Shared::parsed(entity.content),
                        });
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
                        brush.content.faces.push(Face {
                            points,
                            surface,
                            source: Node {
                                lead: std::mem::take(&mut self.pending),
                                text: Some(raw.to_string()),
                            },
                        });
                    } else if let Some(open) = self.entity.as_mut() {
                        let entity = &mut open.content;
                        if !content.starts_with('"') {
                            return Err(error("expected a quoted key and value"));
                        }
                        // A value may run over several lines; every quote
                        // toggles, as in the compiler.
                        let mut item = content.to_string();
                        let mut source = raw.to_string();
                        while item.matches('"').count() % 2 == 1 {
                            let Some((_, more)) = lines.next() else {
                                return Err(error("a quoted value never closes"));
                            };
                            source.push_str(more);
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
                        entity.order.push(Part::Property(entity.properties.len()));
                        entity.properties.push(property);
                        entity.property_text.push(Node {
                            lead: std::mem::take(&mut self.pending),
                            text: Some(source),
                        });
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
        Ok(std::mem::take(&mut self.entities))
    }
}

/// Split `pending` into the text before a `// <kind> N` comment on its last
/// line, the form TrenchBroom writes directly above an opening brace, and
/// that comment.
pub(super) fn split_label(pending: String, kind: &str) -> (String, Option<Label>) {
    let last_start = pending[..pending.len().saturating_sub(1)]
        .rfind('\n')
        .map_or(0, |newline| newline + 1);
    let raw = &pending[last_start..];
    let prefix = format!("// {kind} ");
    let content = raw.trim();
    let Some(digits) = content.strip_prefix(prefix.as_str()) else {
        return (pending, None);
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return (pending, None);
    }
    let Ok(number) = digits.parse() else {
        return (pending, None);
    };
    let Some(content_start) = raw.find(content) else {
        return (pending, None);
    };
    // Leading zeros stay in `before`; the number keeps at least one digit.
    let zeros = digits.len() - digits.trim_start_matches('0').len().max(1);
    let digits_start = content_start + prefix.len();
    let label = Label {
        before: raw[..digits_start + zeros].into(),
        number,
        after: raw[digits_start + digits.len()..].into(),
    };
    let mut lead = pending;
    lead.truncate(last_start);
    (lead, Some(label))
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

/// The texture name at the start of `text`, quotes stripped, and the text
/// after its token.
fn split_texture(text: &str) -> Result<(&str, &str), String> {
    if let Some(quoted) = text.strip_prefix('"') {
        // TrenchBroom quotes a name that contains a space.
        let close = quoted
            .find('"')
            .ok_or("a quoted texture name never closes")?;
        Ok((&quoted[..close], &quoted[close + 1..]))
    } else {
        let end = text.find(char::is_whitespace).unwrap_or(text.len());
        Ok((&text[..end], &text[end..]))
    }
}

/// Where a face line's texture name token sits, quotes included: after the
/// third point and the blanks that follow it. A point holds only numbers,
/// so the third `)` closes the third point.
pub(super) fn texture_span(line: &str) -> Option<Range<usize>> {
    let (close, _) = line.match_indices(')').nth(2)?;
    let token = line[close + 1..].trim_start();
    let (_, rest) = split_texture(token).ok()?;
    Some(line.len() - token.len()..line.len() - rest.len())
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

    let (texture, rest) = split_texture(rest.trim_start())?;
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
