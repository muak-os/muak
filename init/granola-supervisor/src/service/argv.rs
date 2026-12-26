//! Command line argument parsing.

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Default)]
struct Builder {
    args: Vec<String>,
    current: String,
    quote: Option<char>,
}

impl Builder {
    fn accept(&mut self, ch: char) {
        match self.quote {
            Some(opening) if ch == opening => self.quote = None,
            Some(_) => self.current.push(ch),
            None => self.accept_unquoted(ch),
        }
    }

    fn accept_unquoted(&mut self, ch: char) {
        if ch == '"' || ch == '\'' {
            self.quote = Some(ch);
        } else if ch == ' ' || ch == '\t' {
            self.flush();
        } else {
            self.current.push(ch);
        }
    }

    fn flush(&mut self) {
        if self.current.is_empty() {
            return;
        }

        self.args.push(core::mem::take(&mut self.current));
    }
}

/// Splits `command` into argv tokens, respecting single and double quotes.
#[must_use = "the parsed argv is the spawn input"]
pub fn parse(command: &str) -> Vec<String> {
    let mut builder = Builder::default();
    for ch in command.chars() {
        builder.accept(ch);
    }
    builder.flush();

    builder.args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| String::from(*value)).collect()
    }

    #[test]
    fn splits_words_and_whitespace() {
        // ARRANGE
        let command = "/sbin/svc\t--flag  value";

        // ACT
        let argv = parse(command);

        // ASSERT
        assert_eq!(argv, strings(&["/sbin/svc", "--flag", "value"]));
    }

    #[test]
    fn respects_single_quotes() {
        // ARRANGE
        let command = "/sbin/svc --name 'hello world'";

        // ACT
        let argv = parse(command);

        // ASSERT
        assert_eq!(argv, strings(&["/sbin/svc", "--name", "hello world"]));
    }

    #[test]
    fn respects_double_quotes() {
        // ARRANGE
        let command = "/sbin/svc --name \"hello world\"";

        // ACT
        let argv = parse(command);

        // ASSERT
        assert_eq!(argv, strings(&["/sbin/svc", "--name", "hello world"]));
    }

    #[test]
    fn joins_quoted_and_unquoted_parts() {
        // ARRANGE
        let command = "/sbin/svc --value a\"b c\"d";

        // ACT
        let argv = parse(command);

        // ASSERT
        assert_eq!(argv, strings(&["/sbin/svc", "--value", "ab cd"]));
    }

    #[test]
    fn empty_command_returns_no_arguments() {
        // ARRANGE
        let command = "  \t ";

        // ACT
        let argv = parse(command);

        // ASSERT
        assert_eq!(argv, Vec::<String>::new());
    }

    #[test]
    fn unclosed_quote_keeps_remaining_text() {
        // ARRANGE
        let command = "/sbin/svc --name \"hello world";

        // ACT
        let argv = parse(command);

        // ASSERT
        assert_eq!(argv, strings(&["/sbin/svc", "--name", "hello world"]));
    }
}
