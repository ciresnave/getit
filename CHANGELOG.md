# Changelog

## [Unreleased]

- getit no longer prints URLs, and error messages no longer repeat the text of a URL that does
  not parse. 0.1.0 printed the full URL, including any password in it, to standard output.
- Text containing `://` that does not parse as a URL is now an error rather than a file path.
- README: the earlier wording ("No test covers a successful download over TLS") was incorrect; it now
  says "No test covers a successful FTP download over TLS".

## 0.3.3 - 2026-12-27 (allocated by pm-assist; docs only)

- Recorded the mutation run at `c162ef5`.
