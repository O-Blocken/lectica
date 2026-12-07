## Summary

Describe the change and why it is needed.

## Checklist

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `python3 -I -m unittest discover -s scripts/tests`
- [ ] Updated `docs/ARCHITECTURE.md` for every new, moved, removed, or behaviour-changing file, module, dependency, or feature.
- [ ] Every commit follows Conventional Commits.
- [ ] This PR contains no personal data, tokens, cookies, HAR files, databases, or raw API responses.

## Verification

List the commands run and their results. If a command could not run, say which one and why.
