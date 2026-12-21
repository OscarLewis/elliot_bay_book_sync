#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Author,
}

impl Field {
    fn from_key(key: &str) -> Option<Self> {
        match key.to_ascii_lowercase().as_str() {
            "n" | "name" | "t" | "title" => Some(Field::Name),
            "a" | "author" => Some(Field::Author),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Matcher {
    /// Bare word: case-insensitive substring.
    Contains(String),
    /// Quoted: case-insensitive, must match on word boundaries.
    Phrase(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub field: Field,
    pub matcher: Matcher,
    pub negated: bool,
}

/// All terms are ANDed together. When OR/parentheses arrive, turn this
/// into an `Expr` tree (And / Or / Not / Term); the compiler stays the same shape.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    pub terms: Vec<Term>,
}

impl Query {
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }
}

pub fn parse(input: &str) -> Query {
    let mut chars = input.chars().peekable();
    let mut terms = Vec::new();

    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        if chars.peek().is_none() {
            break;
        }

        // A leading '-' negates, but only if something follows it.
        let negated = chars.next_if_eq(&'-').is_some();

        // Read up to whitespace, ':' or '"'.
        let mut head = String::new();
        while let Some(c) = chars.next_if(|c| !c.is_whitespace() && *c != ':' && *c != '"') {
            head.push(c);
        }

        let term = match chars.peek() {
            // `key:value`
            Some(':') => {
                chars.next();
                match Field::from_key(&head) {
                    Some(field) => read_value(&mut chars).map(|m| (field, m)),
                    // Unknown key ("Re:Zero"): treat the whole thing as name text.
                    None => {
                        let rest = match read_value(&mut chars) {
                            Some(Matcher::Contains(v)) | Some(Matcher::Phrase(v)) => v,
                            None => String::new(),
                        };
                        Some((Field::Name, Matcher::Contains(format!("{head}:{rest}"))))
                    }
                }
            }
            // `"quoted"` with no key
            Some('"') if head.is_empty() => read_value(&mut chars).map(|m| (Field::Name, m)),
            // plain word (a stray quote after it is handled next iteration)
            _ if !head.is_empty() => Some((Field::Name, Matcher::Contains(head))),
            _ => {
                chars.next(); // consume stray char so we always make progress
                None
            }
        };

        if let Some((field, matcher)) = term {
            terms.push(Term {
                field,
                matcher,
                negated,
            });
        }
    }

    Query { terms }
}

/// Reads either `"quoted text"` (an unterminated quote runs to the end)
/// or a bare word. Returns `None` for an empty value.
fn read_value(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<Matcher> {
    if chars.next_if_eq(&'"').is_some() {
        let mut s = String::new();
        for c in chars.by_ref() {
            if c == '"' {
                break;
            }
            s.push(c);
        }
        let s = s.trim().to_string();
        return (!s.is_empty()).then_some(Matcher::Phrase(s));
    }

    let mut s = String::new();
    while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
        s.push(c);
    }
    (!s.is_empty()).then_some(Matcher::Contains(s))
}
