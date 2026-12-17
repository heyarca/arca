# Arca licensing proposal

**Private review draft. No public license is granted by this document.**
The proposed licensor is Arca Intelligence, Inc. (the “Company”). Governing
law and final terms remain under review. Third-party licenses still apply.

## Proposed community terms

The proposed grant would cover only first-party Arca application source
that the Company has the right to license. It would permit an individual to
read, run, copy, modify, distribute and host Arca for noncommercial purposes,
subject to the following conditions.

1. **Private use.** You may modify and run Arca solely for yourself without
   publishing your changes. This includes running a private server that only
   you use. Using an unmodified version does not require publishing a fork.
2. **Sharing a modified version.** You must publish the corresponding source
   only if you distribute your modified version to someone else or let others
   use it as a service. This applies even if access is free or by invitation.
   By the first distribution or service access, publish the complete source
   for that version in a freely accessible public repository under these same
   terms. Include the build scripts, notices, change summary and upstream
   revision. Give recipients and service users a prominent link to the exact
   version. Keep it available while distributing or providing that version
   and for 12 months after the last distribution or service access.
3. This obligation concerns Arca code only. Never publish personal data,
   conversations, recordings, credentials, configuration values or unrelated
   projects. Use example configuration and synthetic data. Preserve notices
   and identify modified versions; no trademark license is included.
4. **Commercial rights.** Only Arca Intelligence, Inc. may authorize commercial
   use of the covered Arca software. A separate written license from the Company
   is required for resale, paid hosting, bundling into a commercial offering,
   paid client work or internal business operations, even for private use.
   Publishing source alone does not authorize these uses. No downstream party may grant commercial
   rights to Arca under the community terms.

This is **source-available**, not OSI open source. A ban on business use is
incompatible with [OSD §6](https://opensource.org/osd). The
[AGPLv3](https://www.gnu.org/licenses/agpl-3.0.en.html) permits commercial
use and private modification; its distribution and network source provisions
do not require public posting of every personal fork.

## Rights to resolve before release

- The [draft CLA](CLA.md) grants the Company commercial sublicensing rights
  in submitted contributions. Contributors keep their own copyrights. It
  does not assign exclusive rights, cover earlier commits automatically,
  or grant rights to every public fork. If exclusive ownership is required,
  obtain signed assignments or exclusive grants from all relevant holders,
  including employers, and confirm any necessary formalities with counsel.
- Public forks are not submissions. If Arca must be able to commercialize
  changes never submitted upstream, negotiate those rights separately or
  have counsel draft an express license-back condition.
- Establish a separate inventory for hardware, firmware, product artwork,
  brands, media and sample data before offering those materials. Exclude them
  from the grant unless expressly covered.
- Retain upstream terms for dependencies, the bundled T3 engine, and fonts.
  See [desktop font notices](desktop/apps/desktop/src/assets/fonts/),
  [Watch font notices](apps/arca/ArcaVoiceWatch/Fonts/) and the
  [engine staging script](desktop/apps/electron/scripts/build-engine.sh).
  The standalone [CLA automation](.github/scripts/cla/NOTICE.md) retains AGPL-3.0-only.
- Decide whether to allow ordinary professional use of the unmodified app.
  As drafted, even a founder using Arca for business needs a separate grant.
  Document any exception before marketing it as free.
