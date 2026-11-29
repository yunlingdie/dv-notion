use std::{
    collections::HashMap,
    ffi::OsStr,
    net::{IpAddr, SocketAddr},
    path::Path,
};

/// Reads one required configuration file without consulting or changing the process environment.
pub fn load(path: &Path) -> Result<HashMap<String, String>, &'static str> {
    let contents = std::fs::read_to_string(path)
        .map_err(|_| "Unable to read .env in the current directory; create it from .env.example")?;
    parse(&contents)
}

/// Validates an IP literal and a fixed TCP port, retaining the local development defaults.
pub fn listen_addr(host: Option<&OsStr>, port: Option<&OsStr>) -> Result<SocketAddr, &'static str> {
    let host = host
        .unwrap_or(OsStr::new(""))
        .to_str()
        .ok_or("DV_NOTION_HOST must be an IPv4 or IPv6 address")?
        .trim();
    let host = if host.is_empty() { "127.0.0.1" } else { host };
    let host: IpAddr = host
        .parse()
        .map_err(|_| "DV_NOTION_HOST must be an IPv4 or IPv6 address")?;
    let port = port
        .unwrap_or(OsStr::new(""))
        .to_str()
        .ok_or("DV_NOTION_PORT must be an integer from 1 to 65535")?
        .trim();
    let port = if port.is_empty() { "3000" } else { port };
    let port: u16 = port
        .parse()
        .ok()
        .filter(|port| *port > 0)
        .ok_or("DV_NOTION_PORT must be an integer from 1 to 65535")?;
    Ok(SocketAddr::new(host, port))
}

fn parse(contents: &str) -> Result<HashMap<String, String>, &'static str> {
    let literal = literal_dollars(contents.trim_start_matches('\u{feff}'));
    dotenvy::from_read_iter(literal.as_bytes())
        .collect::<Result<HashMap<_, _>, _>>()
        // Parser errors may contain secret values; return a fixed message instead.
        .map_err(|_| "Unable to parse .env in the current directory")
}

/// dotenvy normally expands unquoted and double-quoted dollars from the system environment.
/// Escape those dollars before parsing while preserving existing quotes, escapes and comments.
fn literal_dollars(contents: &str) -> String {
    let mut output = String::with_capacity(contents.len());
    let mut quote = None;
    let mut escaped = false;
    let mut comment = false;
    let mut previous = '\n';
    for c in contents.chars() {
        if comment {
            comment = c != '\n';
        } else if escaped {
            escaped = false;
        } else if quote == Some('\'') {
            if c == '\'' {
                quote = None;
            }
        } else {
            match c {
                '\\' => escaped = true,
                '"' if quote == Some('"') => quote = None,
                '\'' | '"' if quote.is_none() => quote = Some(c),
                '#' if quote.is_none() && (previous.is_whitespace() || previous == '=') => {
                    comment = true;
                }
                '$' => output.push('\\'),
                _ => {}
            }
        }
        output.push(c);
        previous = c;
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_listen_address_and_port() {
        assert_eq!(
            listen_addr(None, None).unwrap().to_string(),
            "127.0.0.1:3000"
        );
        assert_eq!(
            listen_addr(Some(OsStr::new(" ")), Some(OsStr::new("")))
                .unwrap()
                .to_string(),
            "127.0.0.1:3000"
        );
        for (host, port, expected) in [
            ("0.0.0.0", "8080", "0.0.0.0:8080"),
            ("::1", "65535", "[::1]:65535"),
            (" 127.0.0.1 ", " 1 ", "127.0.0.1:1"),
        ] {
            assert_eq!(
                listen_addr(Some(OsStr::new(host)), Some(OsStr::new(port)))
                    .unwrap()
                    .to_string(),
                expected
            );
        }
        for host in [
            "localhost",
            "127.0.0.1:3000",
            "[::1]",
            "invalid-host-sentinel",
        ] {
            let error = listen_addr(Some(OsStr::new(host)), None).unwrap_err();
            assert!(!error.contains(host));
        }
        for port in ["0", "65536", "-1", "3.5", "invalid-port-sentinel"] {
            let error = listen_addr(None, Some(OsStr::new(port))).unwrap_err();
            assert_eq!(error, "DV_NOTION_PORT must be an integer from 1 to 65535");
        }
    }

    #[test]
    fn reads_file_values_without_environment_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".env");
        std::fs::write(
            &path,
            "PATH='file-only'\nDV_NOTION_EMAIL='owner@example.test'\n",
        )
        .unwrap();
        let values = load(&path).unwrap();
        assert_eq!(values["PATH"], "file-only");
        assert_eq!(values["DV_NOTION_EMAIL"], "owner@example.test");
        assert!(load(&dir.path().join("missing.env")).is_err());
    }

    #[test]
    fn preserves_dollars_quotes_escapes_and_comments_without_expansion() {
        let values = parse(
            r#"
# A comment with an unmatched quote ' and $PATH
PATH=from-file
BARE=$PATH/${HOME}
DOUBLE="$PATH/${HOME}"
SINGLE='$argon2id$v=19$test'
ESCAPED=\$PATH
SLASH="\\$PATH"
QUOTE="it's $PATH"
INLINE=info # A comment with an unmatched quote "
NEXT=${PATH}
HASH=foo#${PATH}
EMPTY=''
MULTILINE="first
$PATH"
"#,
        )
        .unwrap();
        for key in ["BARE", "DOUBLE"] {
            assert_eq!(values[key], "$PATH/${HOME}");
        }
        assert_eq!(values["SINGLE"], "$argon2id$v=19$test");
        assert_eq!(values["ESCAPED"], "$PATH");
        assert_eq!(values["SLASH"], "\\$PATH");
        assert_eq!(values["QUOTE"], "it's $PATH");
        assert_eq!(values["INLINE"], "info");
        assert_eq!(values["NEXT"], "${PATH}");
        assert_eq!(values["HASH"], "foo#${PATH}");
        assert_eq!(values["EMPTY"], "");
        assert_eq!(values["MULTILINE"], "first\n$PATH");
    }

    #[test]
    fn reports_malformed_configuration_without_exposing_values() {
        let error = parse("DV_NOTION_PASSWORD_HASH='secret-sentinel").unwrap_err();
        assert_eq!(error, "Unable to parse .env in the current directory");
        assert!(!error.contains("secret-sentinel"));
        assert_eq!(parse("\u{feff}LEVEL=info\r\n").unwrap()["LEVEL"], "info");
    }
}
