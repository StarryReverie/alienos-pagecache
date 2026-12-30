# AlienOS development guide

AlienOS divides kernel services into isolation domains. Each domain owns a private heap and interacts with other domains through defined interfaces.

## Development documentation

Start at the [agent workspace](docs/agents/README.md). When resuming work, read the [current memory](docs/agents/memory.md).

- [Stage records](docs/agents/records/README.md) track goals, designs, and outcomes.
- [Project rules](docs/agents/rules/README.md) describe constraints that apply to changes.
- [Technical shortcuts](docs/agents/shortcuts/README.md) point to relevant code and findings.
- [Workflows](docs/agents/workflows/README.md) describe recurring development tasks.
- [Templates](docs/agents/templates/README.md) provide starting points for new documents.

## Source tree

- [System overview](src/README.md) and [kernel](src/kernel/)
- [Domains](src/domains/README.md), including [common services](src/domains/common/), [file systems](src/domains/fs/), and [drivers](src/domains/drivers/)
- [Domain libraries](src/domain-lib/README.md) and [interfaces](src/domain-lib/interface/)
- [User space](src/user/README.md)
