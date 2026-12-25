# Security policy

Report vulnerabilities privately through GitHub under [**Security → Report a
vulnerability**](https://github.com/cholzborn-cloud/OrbitBot/security/advisories/new). Include the affected version,
reproduction steps and impact. Please do not open a public issue for it. If the form does not open, open an issue that
only asks for a private contact, without any details. Fixes go into the latest release; older versions get none.

`orbitbotd` runs coding-agent CLIs with their permission prompts off. Treat the
computer they run on as the Orbis' machine, not yours. Directly on a Mac, macOS
instead locks each run into its Orbi's folder, which protects less ([security notes](../docs/legal.md)). It refuses a non-loopback
`HOST` without `AUTH_PASSWORD`; put HTTPS in front (see [Deploy](../docs/deploy.md)). Without a password it wants the
login key from `DATA_DIR/login.key`, also from `127.0.0.1` ([ADR 35](../docs/adr/0035-orbitbot-is-the-users.md)).
Approval rules run before tool calls where the harness supports hooks. On a
`local` computer an Orbi can still read the server's environment; use `COMPUTER=docker` (one
container per Orbi, the default of the VPS install) or a separate SSH computer for real isolation. See [Architecture](../docs/architecture.md).
