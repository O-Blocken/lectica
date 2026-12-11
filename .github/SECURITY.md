# Security Policy

Lectica handles MitID logins, Studica session tokens and student data, so security reports are taken seriously.

## Supported versions

Lectica is in early development and has no stable release yet. Only the latest commit on `main` is supported. Once releases begin, only the most recent release will receive security fixes.

## Reporting a vulnerability

**Do not open a public issue, pull request or discussion for a security problem.**

Report it privately in either of these ways:

- **GitHub:** go to the repository's **Security** tab and choose **Report a vulnerability**.
- **Email:** [GitExperiences@pm.me](mailto:GitExperiences@pm.me) or [o-blocken@proton.me](mailto:o-blocken@proton.me), with "Lectica security" in the subject.

Please include:

- What the problem is and what an attacker could do with it.
- Steps to reproduce, or a proof of concept.
- The commit or version you tested, and your OS.

**Never include real credentials or personal data in a report**: no session tokens, cookies, CPR numbers, real student names, HAR files or unredacted API responses. Redact them, or describe their shape instead.

## What to expect

This is a volunteer project, so response times are best effort:

- An acknowledgement within 7 days.
- An assessment and, if confirmed, a plan for a fix.
- Credit in the release notes once a fix ships, unless you'd rather stay anonymous.

Please give us a reasonable chance to fix the issue before disclosing it publicly.

## In scope

- Leakage of session tokens, cookies or other credentials (logs, disk, crash output, notifications).
- Tokens stored anywhere other than the OS credential store.
- Flaws in the MitID or Unilogin login flow in `mitid-auth`.
- Personal data persisted or exposed beyond what the app needs, including in the local SQLite cache.
- Real personal data committed to the repository, for example in `fixtures/`.
- Dependencies with known vulnerabilities that affect Lectica.

## Out of scope

- Vulnerabilities in Studica, MitID, Unilogin or STIL themselves. Report those to KMD A/S, Digitaliseringsstyrelsen or STIL. Lectica is not affiliated with any of them.
- Attacks that need an already-compromised device or OS user account.
- Rate limiting or availability of Studica's servers.
