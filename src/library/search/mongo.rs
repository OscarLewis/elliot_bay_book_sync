use mongodb::bson::{Document, doc};

use super::query::{Field, Matcher, Query, Term};

impl Query {
    /// Empty query → `{}` (matches everything).
    pub fn to_book_filter(&self) -> Document {
        match self.terms.as_slice() {
            [] => doc! {},
            [one] => one.to_book_filter(),
            many => doc! { "$and": many.iter().map(Term::to_book_filter).collect::<Vec<_>>() },
        }
    }
}

impl Term {
    fn to_book_filter(&self) -> Document {
        let regex = self.matcher.to_regex_doc();

        let cond = match self.field {
            // Same fallback the sort uses: title, else filename-derived name.
            Field::Name => doc! { "$or": [
                { "title": regex.clone() },
                { "name": regex },
            ]},
            Field::Author => doc! { "author": regex },
        };

        if self.negated {
            // $nor also matches docs where the field is missing, which is what we want:
            // `-a:king` should keep books with no author.
            doc! { "$nor": [cond] }
        } else {
            cond
        }
    }
}

impl Matcher {
    fn to_regex_doc(&self) -> Document {
        let pattern = match self {
            Matcher::Contains(s) => regex::escape(s),
            Matcher::Phrase(s) => format!(r"\b{}\b", regex::escape(s)),
        };
        doc! { "$regex": pattern, "$options": "i" }
    }
}
