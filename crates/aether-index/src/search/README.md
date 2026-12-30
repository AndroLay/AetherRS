# The search language

What somebody types is taken apart once. After that, every name is compared with plain values and no text is read again.

| File | What it does |
| --- | --- |
| `query.rs` | Cuts the text into words and filters: spaces, `"quotes"`, `-not`, `date:this week` |
| `filter.rs` | One filter, such as `ext:pdf` or `size:>10mb`, and whether a file fits it |
| `kind.rs` | Pictures, documents, programs and so on, told from the ending of a name |
| `word.rs` | One word, and how it is found quickly in a great many names |
| `close.rs` | Names that only come close: a slip of the fingers, or the first letters of the words |
| `score.rs` | Which of two names fits better, and where the words of a name start |

A search goes through four steps: take the text apart (`Query::parse`), collect candidates, check them (`Query::passes`), and score
them (`rank`). The steps don't know each other, so one can be changed and tested alone.

Rules:

- A word is found in the name of a file or in the name of any folder above it.
- A filter with a value that means nothing (`size:>many`) fits nothing, so that a typing mistake is noticed.
- Cheap filters come first. The ones that open a file or ask Windows about it come last and stop when the time is up.
