//! Low-level access stays here. A libyaml parser can be used either for
//! scanning or for parsing, never both, and owns its input cursor by address.
use libyaml_rs::{
    YAML_FLOW_MAPPING_STYLE, YAML_FLOW_SEQUENCE_STYLE, YAML_UTF8_ENCODING, yaml_event_delete,
    yaml_event_t,
    yaml_event_type_t::*,
    yaml_parser_delete, yaml_parser_initialize, yaml_parser_parse, yaml_parser_scan,
    yaml_parser_set_encoding, yaml_parser_set_input_string, yaml_parser_t,
    yaml_scalar_style_t::{self, *},
    yaml_token_delete,
    yaml_token_type_t::*,
};
use std::{ffi::CStr, marker::PhantomData, mem::MaybeUninit, ops::Range, ptr};

pub(super) struct Problem {
    pub offset: usize,
    pub message: String,
}

pub(super) struct Token {
    pub range: Range<usize>,
    pub kind: Option<&'static str>,
}

pub(super) struct Event(yaml_event_t);

struct Reader<'a> {
    raw: *mut yaml_parser_t,
    input: PhantomData<&'a str>,
}

pub(super) fn events(source: &str) -> impl Iterator<Item = Result<Event, Problem>> {
    let mut reader = Reader::new(source);
    std::iter::from_fn(move || reader.event())
}

pub(super) fn tokens(source: &str) -> impl Iterator<Item = Result<Token, Problem>> {
    let mut reader = Reader::new(source);
    std::iter::from_fn(move || reader.token())
}

impl<'a> Reader<'a> {
    fn new(source: &'a str) -> Self {
        // SAFETY: initialization writes the parser. The input setter retains
        // pointers to both this allocation and the borrowed bytes. Neither
        // moves or expires before Drop, even if the iterator itself moves.
        let raw = Box::into_raw(Box::<yaml_parser_t>::new_uninit()).cast::<yaml_parser_t>();
        unsafe {
            assert!(yaml_parser_initialize(raw).ok);
            // Encoding detection would consume a leading BOM without
            // including its bytes in the parser's marks.
            yaml_parser_set_encoding(raw, YAML_UTF8_ENCODING);
            yaml_parser_set_input_string(raw, source.as_ptr(), source.len() as u64);
        }
        Self {
            raw,
            input: PhantomData,
        }
    }

    fn event(&mut self) -> Option<Result<Event, Problem>> {
        let mut value = MaybeUninit::uninit();
        // SAFETY: the unique parser writes one event on success. Event owns
        // the returned allocations until it is dropped.
        let event = unsafe {
            if yaml_parser_parse(self.raw, value.as_mut_ptr()).fail {
                return Some(Err(self.problem()));
            }
            Event(value.assume_init())
        };
        (!matches!(event.0.type_, YAML_STREAM_END_EVENT | YAML_NO_EVENT)).then_some(Ok(event))
    }

    fn token(&mut self) -> Option<Result<Token, Problem>> {
        let mut value = MaybeUninit::uninit();
        // SAFETY: only read an initialized token and only inspect its scalar
        // field when the discriminant identifies a scalar. No pointers escape.
        unsafe {
            if yaml_parser_scan(self.raw, value.as_mut_ptr()).fail {
                return Some(Err(self.problem()));
            }
            let mut token = value.assume_init();
            let range = token.start_mark.index as usize..token.end_mark.index as usize;
            let end = matches!(token.type_, YAML_STREAM_END_TOKEN | YAML_NO_TOKEN);
            let kind = match token.type_ {
                YAML_VERSION_DIRECTIVE_TOKEN | YAML_TAG_DIRECTIVE_TOKEN => Some("directive"),
                YAML_ANCHOR_TOKEN => Some("anchor"),
                YAML_TAG_TOKEN => Some("tag"),
                YAML_ALIAS_TOKEN => Some("alias"),
                YAML_SCALAR_TOKEN => Some(match token.data.scalar.style {
                    YAML_LITERAL_SCALAR_STYLE | YAML_FOLDED_SCALAR_STYLE => "block_scalar",
                    YAML_DOUBLE_QUOTED_SCALAR_STYLE | YAML_SINGLE_QUOTED_SCALAR_STYLE => {
                        "quoted_scalar"
                    }
                    _ => "plain_scalar",
                }),
                _ => None,
            };
            yaml_token_delete(&mut token);
            (!end).then_some(Ok(Token { range, kind }))
        }
    }

    fn problem(&self) -> Problem {
        // SAFETY: called only after a failed scan/parse. The message, when
        // present, is a NUL-terminated string owned by libyaml.
        unsafe {
            let p = &*self.raw;
            let message = if p.problem.is_null() {
                "Invalid YAML".to_owned()
            } else {
                CStr::from_ptr(p.problem.cast())
                    .to_string_lossy()
                    .into_owned()
            };
            Problem {
                message,
                offset: p.problem_mark.index as usize,
            }
        }
    }
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        // SAFETY: pair each successful initialization with one deletion and
        // return the original Box allocation, whose contents are now dead.
        unsafe {
            yaml_parser_delete(self.raw);
            drop(Box::from_raw(self.raw.cast::<MaybeUninit<yaml_parser_t>>()));
        }
    }
}

impl Event {
    pub fn range(&self) -> Range<usize> {
        self.0.start_mark.index as usize..self.0.end_mark.index as usize
    }

    pub fn opens(&self) -> Option<&'static str> {
        // SAFETY: the event type selects the initialized union field.
        unsafe {
            match self.0.type_ {
                YAML_DOCUMENT_START_EVENT => Some("document"),
                YAML_MAPPING_START_EVENT => Some(
                    if self.0.data.mapping_start.style == YAML_FLOW_MAPPING_STYLE {
                        "flow_mapping"
                    } else {
                        "block_mapping"
                    },
                ),
                YAML_SEQUENCE_START_EVENT => Some(
                    if self.0.data.sequence_start.style == YAML_FLOW_SEQUENCE_STYLE {
                        "flow_sequence"
                    } else {
                        "block_sequence"
                    },
                ),
                _ => None,
            }
        }
    }

    pub fn closes(&self) -> bool {
        matches!(
            self.0.type_,
            YAML_DOCUMENT_END_EVENT | YAML_MAPPING_END_EVENT | YAML_SEQUENCE_END_EVENT
        )
    }

    pub fn same(&self, other: &Self) -> bool {
        self.0.type_ == other.0.type_
            && self.opens() == other.opens()
            && self.properties() == other.properties()
            && self.scalar() == other.scalar()
    }

    fn scalar(&self) -> Option<(yaml_scalar_style_t, &[u8])> {
        if self.0.type_ != YAML_SCALAR_EVENT {
            return None;
        }
        // SAFETY: the parser supplies a buffer of length bytes, including
        // embedded NULs. The borrow ends before the event is deleted.
        unsafe {
            let value = self.0.data.scalar;
            Some((
                value.style,
                std::slice::from_raw_parts(value.value, value.length as usize),
            ))
        }
    }

    fn properties(&self) -> (Option<&CStr>, Option<&CStr>) {
        // SAFETY: only read the active union field. Anchors and tags are
        // nullable C strings which live as long as this event.
        unsafe {
            let data = &self.0.data;
            let (anchor, tag) = match self.0.type_ {
                YAML_ALIAS_EVENT => (data.alias.anchor, ptr::null_mut()),
                YAML_SCALAR_EVENT => (data.scalar.anchor, data.scalar.tag),
                YAML_MAPPING_START_EVENT => (data.mapping_start.anchor, data.mapping_start.tag),
                YAML_SEQUENCE_START_EVENT => (data.sequence_start.anchor, data.sequence_start.tag),
                _ => return (None, None),
            };
            let name = |p: *mut u8| (!p.is_null()).then(|| CStr::from_ptr(p.cast()));
            (name(anchor), name(tag))
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: each initialized event has a single owner.
        unsafe {
            yaml_event_delete(&mut self.0);
        }
    }
}
