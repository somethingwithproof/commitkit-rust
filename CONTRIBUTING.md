# Contributing to CommitKit

Thank you for considering contributing to CommitKit! This document provides guidelines and instructions for contributing to make the process smooth for everyone.

## Code of Conduct

By participating in this project, you agree to abide by our Code of Conduct. Please be respectful and considerate of others.

## Getting Started

1. **Fork the repository** on GitHub
2. **Clone your fork**:
   ```sh
   git clone https://github.com/your-username/commitkit-rust.git
   cd commitkit-rust
   ```
3. **Set up the development environment**:
   ```sh
   cargo build
   ```
4. **Create a branch** for your changes:
   ```sh
   git checkout -b feature/amazing-feature
   ```

## Development Workflow

### Running Tests

Run the tests to make sure everything works:

```sh
cargo test
```

### Code Formatting

Run rustfmt to ensure your code is properly formatted:

```sh
cargo fmt
```

### Linting

Check for potential issues with clippy:

```sh
cargo clippy -- -D warnings
```

## Conventional Commits

This project uses [Conventional Commits](https://www.conventionalcommits.org/) for commit messages. The format is:

```
<type>([optional scope]): <description>

[optional body]

[optional footer(s)]
```

Types include:
- `feat`: A new feature
- `fix`: A bug fix
- `docs`: Documentation changes
- `style`: Changes that do not affect code meaning
- `refactor`: Code changes that neither fix a bug nor add a feature
- `perf`: Performance improvements
- `test`: Adding or fixing tests
- `build`: Changes to the build system or dependencies
- `ci`: Changes to CI configuration
- `chore`: Other changes that don't modify source files
- `revert`: Revert a previous commit

Examples:
```
feat(cli): add support for custom templates
fix(parser): handle empty commit messages
docs: update installation instructions
```

## Pull Request Process

1. **Update the README.md** if necessary with details of changes to the interface.
2. **Add tests** for new functionality.
3. **Update the CHANGELOG.md** with details of your changes under the "Unreleased" section.
4. **Submit your pull request** against the `main` branch.
5. The pull request must **pass all CI checks**.
6. Your pull request will be reviewed by maintainers who may suggest changes.

## Release Process

Maintainers prepare and publish releases in separate steps. Pushes to `main`
run the release checks without creating tags or publishing releases.

1. Run **Semantic Versioning** on `main`. Choose a [SemVer](https://semver.org/)
   bump from the highest stable `vX.Y.Z` tag. The historical `v1.0.0` tag still
   declares `0.1.0` in Cargo. For example, a minor bump from that tag prepares
   `1.1.0`. The workflow uses the existing repository token to push a
   `release/vX.Y.Z` branch and open a pull request against `main`.
2. Review the version in `Cargo.toml` and the local `commitkit` entry in
   `Cargo.lock`. Check the dated release notes in `CHANGELOG.md` and edit them
   in the PR as needed. Merge after review and successful CI.
3. While the merge is still the tip of `main`, run **Release** on `main` with
   the exact version, such as `1.1.0`. The workflow tests the locked build,
   checks the CLI version and verifies the merged release PR. It creates the
   tag on that commit and publishes the reviewed notes along with GitHub's
   generated notes.
4. Run **SLSA Level 3 Provenance** against the published tag. Releases created
   with the workflow token do not trigger the release event workflow. Use
   `gh workflow run slsa-provenance.yml --ref vX.Y.Z -f language=rust` with
   the actual tag. Check the resulting artifacts and provenance before
   announcing the release.

If `main` advances before publication, keep the pending version. Create a
fresh `release/vX.Y.Z` branch from the new tip and update that version's release
notes to include the intervening changes. Open a PR manually, repeat the review
and CI checks, merge and dispatch **Release** again. **Semantic Versioning**
refuses to bump an unpublished version.

If publication stops after creating the tag, check whether GitHub already
published the release. Confirm the tag points to the exact reviewed merge that
passed the release checks. If only the GitHub release is missing, complete it
manually using that existing tag and the reviewed notes. Stop and investigate
any tag mismatch. The workflow never moves a tag.

Run `python3 -m unittest discover -s .github/scripts` with Python 3.11 or newer
to exercise version preparation and validation locally without publishing.

## Documentation

Good documentation is crucial. When adding new features, please add appropriate documentation:

- Code comments explaining "why" not "what"
- Update README.md with usage instructions if applicable
- Update CHANGELOG.md with a description of your changes

## Community

For questions or discussions, please use GitHub Discussions.

---

Thank you for contributing to CommitKit!
