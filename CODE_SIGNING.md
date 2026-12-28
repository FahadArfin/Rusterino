# Code signing policy

Rusterino is a portable Windows chat client. Check the [release notes](https://github.com/FahadArfin/Rusterino/releases/latest) for the signing status of each build. Treat downloads as unsigned unless you verify a valid Windows signature. See the [privacy policy](PRIVACY.md) for network services, local storage and removal.

## Responsibility

[**FahadArfin**](https://github.com/FahadArfin) is the committer, reviewer and signing approver. Team members must use multi-factor authentication on GitHub and SignPath. The maintainer reviews outside contributions, including dependencies, build scripts and workflow changes, before merging. Report suspected misuse to the maintainer without posting credentials.

## Releases

GitHub-hosted Windows runners build the public source with locked dependencies, run tests and check startup. Only builds from main are eligible for release signing. Pull requests cannot request signatures. The approver must check the commit, workflow run and artifact origin and manually approve each SignPath request. Only the Rusterino executable built from this repository is eligible.

For releases approved and signed through the Foundation, the attribution is **Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/)**. The Foundation appears as publisher and can revoke its certificate. This attribution does not imply that the project has already been accepted.

The signing workflow requires a valid timestamped Authenticode signature before repackaging. A failed or expired signing request blocks that release. GitHub build attestations and SHA-256 checksums cover the final EXE and ZIP independently of Windows signing. See [verification instructions](README.md#verify-a-download).

## Maintainer configuration

After acceptance, connect only this repository using the [SignPath GitHub integration](https://docs.signpath.io/trusted-build-systems/github). Require GitHub-hosted builds from main and manual approval. Configure the uploaded ZIP to sign only its root `Rusterino.exe`, enforcing ProductName `Rusterino` and matching file and product versions. Set up the submitter separately from the approver.

Store the submitter token in the Actions secret `SIGNPATH_API_TOKEN`. Set repository variables `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_SIGNING_POLICY_SLUG` and `SIGNPATH_ARTIFACT_CONFIGURATION_SLUG` from SignPath. Set `WINDOWS_SIGNING` to `signpath` last. Run Windows desktop on main and approve the matching request in SignPath. The workflow waits up to four hours. Verify the publisher on the downloaded EXE and its copy in the ZIP.

An unset `WINDOWS_SIGNING` permits unsigned releases during onboarding. The separate value `enabled` selects the existing Microsoft signing path. Unknown values block publication.
