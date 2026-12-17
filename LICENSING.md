# Arca licensing proposal

**Private review draft. No public license is granted by this document.**
The exact corporate rights holder, governing law and final agreement are
pending. Existing third-party licenses continue to apply.

## Proposed community terms

The proposed grant would cover only first-party Arca application source
that the Company has the right to license. It would permit an individual to
read, run, copy, modify, and redistribute that source for personal,
noncommercial purposes, subject to the following conditions.

1. An unmodified copy can be used by referring to the Company's public source
   release. No duplicate publication is necessary.
2. Anyone making a modified version must publish the complete corresponding
   Arca source, including build scripts, notices, a change summary and the
   exact upstream revision, under these same terms in a freely accessible
   public repository, even if the modified version is used only privately.
   Proposed deadline: before first use or distribution and no later than
   30 days after modification. Keep it available throughout use and for
   12 months after last use or distribution. A public fork is sufficient.
3. This obligation concerns Arca code only. Never publish personal data,
   conversations, recordings, credentials, configuration values or unrelated
   projects. Use example configuration and synthetic data. Preserve notices
   and identify modified versions; no trademark license is included.
4. Commercial use requires a separate written agreement from the Company,
   including resale, paid hosting, bundling into a commercial offering,
   use in paid client work or internal business operations. Publishing source
   alone does not authorize these uses. No downstream party may grant commercial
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
