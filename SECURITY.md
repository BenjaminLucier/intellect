# Security policy

## Supported versions

Only the latest release receives security fixes.

## Reporting a vulnerability

Please report vulnerabilities privately through GitHub:
[Report a vulnerability](https://github.com/BenjaminLucier/intellect/security/advisories/new).
If you can't use GitHub, email benjaminlucier@gmail.com instead. Please don't open a public
issue or PR for a suspected vulnerability.

You can expect an acknowledgement within 3 working days. Fixes are coordinated
with you, and details are disclosed publicly once a fixed release is available,
or after 90 days at the latest.

## Scope

In scope: the code in this repository, in particular

- an API key that reaches a log, a `Debug` output or an error message;
- a tool call that runs after a hook refused or paused it;
- a tool that is run without being in the agent's set;
- undefined behaviour, in this crate or reached through its public API.

A model's reply is untrusted input: the crate passes tool arguments to your tools as the model
wrote them, and what your tools do with them is yours to check. The `Completions` client sends each
request, with the whole thread, to the server you name and to nowhere else.

Out of scope:

- Vulnerabilities in dependencies that don't affect this code. Report them
  upstream; fixes are picked up through Dependabot.
- Tools, hooks, stores and models defined outside this repository, and the model providers they
  call. Report a provider's problems to the provider.

## Safe harbour

Good-faith research that follows this policy, avoids accessing other people's
data, and gives us reasonable time to fix issues will not be pursued by the
maintainers.
