# Audit: plain, readable sentences in docs/

- **Issue:** [#1424](https://github.com/quakecstudio/editor/issues/1424) (`L-221`)
- **Date:** 2026-12-17
- **Rules:** [`.claude/rules/plain-writing.md`](../../.claude/rules/plain-writing.md)

This audit covers every Markdown file that git tracks under `docs/`: 197 files. 167 were
rewritten and 28 were already plain.

## The rules

The rules file above has them in full. In short:

- One idea to a sentence.
- A condition and its exceptions are a list, not nested clauses.
- Every "it" and "one" has one clear meaning.
- A term is explained where it is first used.

## How the files were read

1. A script listed every sentence of more than 40 words in each file. A quotation of code counts as
   one word.
2. Each sentence listed was read with the text around it, and rewritten when it broke a rule. A
   sentence was kept when it was only a list of names, a table cell or a quotation.
3. A file with no sentence listed was read whole.

A shorter sentence in a long file was read only where it stood next to one that was rewritten. The
rules hold for any of them when the text is next changed.

## What was checked

- Every statement ID in `docs/spec/requirements.tsv` is the same before and after, with the same
  status.
- Every quotation and code span in the old text was searched for in the new text.
- No wrapped line starts a list in the middle of a code span.

## The files

| File | Result |
| --- | --- |
| [`adr/0000-template.md`](../adr/0000-template.md) | already plain |
| [`adr/0001-record-decisions.md`](../adr/0001-record-decisions.md) | already plain |
| [`adr/0002-license-model.md`](../adr/0002-license-model.md) | rewritten |
| [`adr/0003-ui-framework.md`](../adr/0003-ui-framework.md) | rewritten |
| [`adr/0004-preview-host-base.md`](../adr/0004-preview-host-base.md) | rewritten |
| [`adr/0005-default-preview-target.md`](../adr/0005-default-preview-target.md) | rewritten |
| [`adr/0006-product-name.md`](../adr/0006-product-name.md) | rewritten |
| [`adr/0007-mvp-scope.md`](../adr/0007-mvp-scope.md) | rewritten |
| [`adr/0008-game-directories.md`](../adr/0008-game-directories.md) | rewritten |
| [`adr/0009-test-readiness-bar.md`](../adr/0009-test-readiness-bar.md) | rewritten |
| [`adr/0010-visual-design.md`](../adr/0010-visual-design.md) | rewritten |
| [`adr/0011-app-directories.md`](../adr/0011-app-directories.md) | already plain |
| [`adr/0012-bsp-loader-default.md`](../adr/0012-bsp-loader-default.md) | rewritten |
| [`adr/0013-differential-coverage-bar.md`](../adr/0013-differential-coverage-bar.md) | rewritten |
| [`adr/0014-engine-fact-sources.md`](../adr/0014-engine-fact-sources.md) | rewritten |
| [`adr/0015-darkplaces-client-menu-fact-sources.md`](../adr/0015-darkplaces-client-menu-fact-sources.md) | rewritten |
| [`adr/0016-quakespasm-lineage-fact-sources.md`](../adr/0016-quakespasm-lineage-fact-sources.md) | already plain |
| [`adr/0017-port-fteqcc.md`](../adr/0017-port-fteqcc.md) | already plain |
| [`adr/0018-quakespasm-lineage-porting-upstreams.md`](../adr/0018-quakespasm-lineage-porting-upstreams.md) | rewritten |
| [`adr/0019-confirm-renames-of-map-names.md`](../adr/0019-confirm-renames-of-map-names.md) | rewritten |
| [`adr/0020-compiler-compatibility-tiers.md`](../adr/0020-compiler-compatibility-tiers.md) | rewritten |
| [`adr/0021-zed-porting-upstream.md`](../adr/0021-zed-porting-upstream.md) | rewritten |
| [`adr/0022-distinct-warnings-at-one-span.md`](../adr/0022-distinct-warnings-at-one-span.md) | rewritten |
| [`adr/0023-ericw-tools-porting-upstream.md`](../adr/0023-ericw-tools-porting-upstream.md) | rewritten |
| [`adr/0024-unsafe-for-macos-open-documents.md`](../adr/0024-unsafe-for-macos-open-documents.md) | rewritten |
| [`adr/0025-ericw-tools-vis-and-light.md`](../adr/0025-ericw-tools-vis-and-light.md) | rewritten |
| [`adr/0026-preview-host-later-engine-improvements.md`](../adr/0026-preview-host-later-engine-improvements.md) | rewritten |
| [`adr/0027-advanced-lighting.md`](../adr/0027-advanced-lighting.md) | rewritten |
| [`adr/0028-embedded-game-view.md`](../adr/0028-embedded-game-view.md) | rewritten |
| [`adr/0029-license-review.md`](../adr/0029-license-review.md) | rewritten |
| [`adr/0030-fteqw-iqm-porting-upstream.md`](../adr/0030-fteqw-iqm-porting-upstream.md) | rewritten |
| [`adr/0031-bots-and-local-players.md`](../adr/0031-bots-and-local-players.md) | already plain |
| [`adr/0032-compiler-crate-boundaries.md`](../adr/0032-compiler-crate-boundaries.md) | rewritten |
| [`adr/0033-game-seam.md`](../adr/0033-game-seam.md) | rewritten |
| [`adr/0034-one-place-for-what-a-project-plays.md`](../adr/0034-one-place-for-what-a-project-plays.md) | rewritten |
| [`adr/README.md`](../adr/README.md) | already plain |
| [`agent-reference/README.md`](../agent-reference/README.md) | already plain |
| [`agent-reference/entities.md`](../agent-reference/entities.md) | already plain |
| [`agent-reference/items.md`](../agent-reference/items.md) | rewritten |
| [`agent-reference/language-fteqcc.md`](../agent-reference/language-fteqcc.md) | rewritten |
| [`agent-reference/language-rerelease.md`](../agent-reference/language-rerelease.md) | rewritten |
| [`agent-reference/language-vanilla.md`](../agent-reference/language-vanilla.md) | rewritten |
| [`agent-reference/maps.md`](../agent-reference/maps.md) | rewritten |
| [`agent-reference/models.md`](../agent-reference/models.md) | rewritten |
| [`agent-reference/monsters.md`](../agent-reference/monsters.md) | rewritten |
| [`agent-reference/quakec.md`](../agent-reference/quakec.md) | rewritten |
| [`agent-reference/triggers.md`](../agent-reference/triggers.md) | rewritten |
| [`agent-reference/weapons.md`](../agent-reference/weapons.md) | rewritten |
| [`agent-reference/workflow.md`](../agent-reference/workflow.md) | already plain |
| [`agents/README.md`](../agents/README.md) | rewritten |
| [`agents/play-testing.md`](../agents/play-testing.md) | rewritten |
| [`architecture.md`](../architecture.md) | rewritten |
| [`audits/accessibility.md`](../audits/accessibility.md) | rewritten |
| [`audits/api-surface.md`](../audits/api-surface.md) | rewritten |
| [`audits/boundaries-and-conv-17.md`](../audits/boundaries-and-conv-17.md) | rewritten |
| [`audits/conv-17-l0-l3.md`](../audits/conv-17-l0-l3.md) | rewritten |
| [`audits/conv-17-since-653.md`](../audits/conv-17-since-653.md) | rewritten |
| [`audits/game-seam.md`](../audits/game-seam.md) | rewritten |
| [`audits/perf.md`](../audits/perf.md) | rewritten |
| [`audits/readability.md`](../audits/readability.md) | already plain |
| [`audits/trenchbroom-parity.md`](../audits/trenchbroom-parity.md) | rewritten |
| [`audits/usability.md`](../audits/usability.md) | rewritten |
| [`ci.md`](../ci.md) | rewritten |
| [`commands.md`](../commands.md) | rewritten at its source: the command descriptions in `crates/` |
| [`compatibility.md`](../compatibility.md) | rewritten at its source: `corpus/compatibility.toml` and `xtask/src/compatibility.rs` |
| [`conventions.md`](../conventions.md) | rewritten |
| [`design/README.md`](../design/README.md) | already plain |
| [`design/back-end.md`](../design/back-end.md) | rewritten |
| [`design/design-doc.md`](../design/design-doc.md) | rewritten |
| [`design/extended-qbsp.md`](../design/extended-qbsp.md) | rewritten |
| [`design/games.md`](../design/games.md) | rewritten |
| [`design/new-project.md`](../design/new-project.md) | rewritten |
| [`design/semantic-model.md`](../design/semantic-model.md) | rewritten |
| [`design/usability.md`](../design/usability.md) | rewritten |
| [`design/visual.md`](../design/visual.md) | rewritten |
| [`game-data.md`](../game-data.md) | rewritten |
| [`gates/p0.md`](../gates/p0.md) | already plain |
| [`gates/p1.md`](../gates/p1.md) | rewritten |
| [`gates/p2.md`](../gates/p2.md) | rewritten |
| [`gates/p3.md`](../gates/p3.md) | rewritten |
| [`gates/p4.md`](../gates/p4.md) | rewritten |
| [`gates/p5.md`](../gates/p5.md) | rewritten |
| [`gates/p6.md`](../gates/p6.md) | rewritten |
| [`gates/p7.md`](../gates/p7.md) | rewritten |
| [`gates/perf-mvp.md`](../gates/perf-mvp.md) | already plain |
| [`keymap.md`](../keymap.md) | rewritten at its source: the command descriptions in `crates/` |
| [`layers.md`](../layers.md) | rewritten |
| [`map-editor.md`](../map-editor.md) | rewritten |
| [`mcp.md`](../mcp.md) | not yet done |
| [`perf-budgets.md`](../perf-budgets.md) | rewritten |
| [`play-tests/2026-12-14.md`](../play-tests/2026-12-14.md) | rewritten |
| [`play-tests/2026-12-15.md`](../play-tests/2026-12-15.md) | rewritten |
| [`play-tests/2026-12-16-hexen2.md`](../play-tests/2026-12-16-hexen2.md) | already plain |
| [`play-tests/2026-12-16.md`](../play-tests/2026-12-16.md) | already plain |
| [`porting.md`](../porting.md) | rewritten |
| [`privacy.md`](../privacy.md) | already plain |
| [`readiness/_template.md`](../readiness/_template.md) | already plain |
| [`readiness/p1-r0.md`](../readiness/p1-r0.md) | rewritten |
| [`readiness/p1-r1.md`](../readiness/p1-r1.md) | rewritten |
| [`readiness/p1-r2.md`](../readiness/p1-r2.md) | rewritten |
| [`readiness/p1-rg.md`](../readiness/p1-rg.md) | rewritten |
| [`readiness/p2-r1.md`](../readiness/p2-r1.md) | rewritten |
| [`readiness/p2-r1b.md`](../readiness/p2-r1b.md) | rewritten |
| [`readiness/p2-r2.md`](../readiness/p2-r2.md) | rewritten |
| [`readiness/p2-r3.md`](../readiness/p2-r3.md) | rewritten |
| [`readiness/p2-r5.md`](../readiness/p2-r5.md) | already plain |
| [`readiness/p2-ra.md`](../readiness/p2-ra.md) | rewritten |
| [`releasing.md`](../releasing.md) | not yet done |
| [`risks.md`](../risks.md) | rewritten |
| [`roadmap.md`](../roadmap.md) | rewritten |
| [`scope.md`](../scope.md) | rewritten |
| [`settings.md`](../settings.md) | already plain |
| [`spec/README.md`](../spec/README.md) | rewritten |
| [`spec/_template.md`](../spec/_template.md) | already plain |
| [`spec/agent-play.md`](../spec/agent-play.md) | rewritten |
| [`spec/balance.md`](../spec/balance.md) | rewritten |
| [`spec/bots.md`](../spec/bots.md) | rewritten |
| [`spec/bridge-protocol.md`](../spec/bridge-protocol.md) | rewritten |
| [`spec/bsp.md`](../spec/bsp.md) | rewritten |
| [`spec/budget.md`](../spec/budget.md) | rewritten |
| [`spec/builtins.md`](../spec/builtins.md) | rewritten |
| [`spec/csqc-menuqc.md`](../spec/csqc-menuqc.md) | rewritten |
| [`spec/dialect-fteqcc-rerelease.md`](../spec/dialect-fteqcc-rerelease.md) | rewritten |
| [`spec/dialect-fteqcc.md`](../spec/dialect-fteqcc.md) | rewritten |
| [`spec/dialect-gmqcc.md`](../spec/dialect-gmqcc.md) | rewritten |
| [`spec/differential.md`](../spec/differential.md) | rewritten |
| [`spec/edicts.md`](../spec/edicts.md) | rewritten |
| [`spec/engine-targets.md`](../spec/engine-targets.md) | rewritten |
| [`spec/engine/client.md`](../spec/engine/client.md) | rewritten |
| [`spec/engine/console.md`](../spec/engine/console.md) | rewritten |
| [`spec/engine/hud.md`](../spec/engine/hud.md) | rewritten |
| [`spec/engine/input.md`](../spec/engine/input.md) | rewritten |
| [`spec/engine/menu.md`](../spec/engine/menu.md) | rewritten |
| [`spec/engine/move.md`](../spec/engine/move.md) | rewritten |
| [`spec/engine/net.md`](../spec/engine/net.md) | rewritten |
| [`spec/engine/particles.md`](../spec/engine/particles.md) | rewritten |
| [`spec/engine/physics.md`](../spec/engine/physics.md) | rewritten |
| [`spec/engine/rerelease.md`](../spec/engine/rerelease.md) | rewritten |
| [`spec/engine/sound.md`](../spec/engine/sound.md) | rewritten |
| [`spec/engine/view-diff.md`](../spec/engine/view-diff.md) | rewritten |
| [`spec/engine/view.md`](../spec/engine/view.md) | rewritten |
| [`spec/engine/world.md`](../spec/engine/world.md) | rewritten |
| [`spec/example.md`](../spec/example.md) | rewritten |
| [`spec/filesystem.md`](../spec/filesystem.md) | rewritten |
| [`spec/fire.md`](../spec/fire.md) | rewritten |
| [`spec/hexen2.md`](../spec/hexen2.md) | rewritten |
| [`spec/inventory-l2.md`](../spec/inventory-l2.md) | rewritten |
| [`spec/inventory-l3.md`](../spec/inventory-l3.md) | rewritten |
| [`spec/inventory-l4.md`](../spec/inventory-l4.md) | rewritten |
| [`spec/language-diagnostics.md`](../spec/language-diagnostics.md) | rewritten |
| [`spec/language.md`](../spec/language.md) | rewritten |
| [`spec/light.md`](../spec/light.md) | rewritten |
| [`spec/limits.md`](../spec/limits.md) | rewritten |
| [`spec/lno.md`](../spec/lno.md) | rewritten |
| [`spec/map-release.md`](../spec/map-release.md) | rewritten |
| [`spec/map.md`](../spec/map.md) | rewritten |
| [`spec/md5.md`](../spec/md5.md) | rewritten |
| [`spec/mdl.md`](../spec/mdl.md) | rewritten |
| [`spec/mod-files.md`](../spec/mod-files.md) | rewritten |
| [`spec/pak.md`](../spec/pak.md) | rewritten |
| [`spec/progs.md`](../spec/progs.md) | rewritten |
| [`spec/project-file.md`](../spec/project-file.md) | rewritten |
| [`spec/qbsp.md`](../spec/qbsp.md) | rewritten |
| [`spec/qc-tests.md`](../spec/qc-tests.md) | rewritten |
| [`spec/quakeworld.md`](../spec/quakeworld.md) | rewritten |
| [`spec/render.md`](../spec/render.md) | rewritten |
| [`spec/scenario.md`](../spec/scenario.md) | rewritten |
| [`spec/spr.md`](../spec/spr.md) | rewritten |
| [`spec/starts.md`](../spec/starts.md) | rewritten |
| [`spec/trace.md`](../spec/trace.md) | rewritten |
| [`spec/vectors/bsp/README.md`](../spec/vectors/bsp/README.md) | rewritten |
| [`spec/vectors/light/README.md`](../spec/vectors/light/README.md) | rewritten |
| [`spec/vectors/map/README.md`](../spec/vectors/map/README.md) | rewritten |
| [`spec/vectors/mdl/README.md`](../spec/vectors/mdl/README.md) | rewritten |
| [`spec/vectors/progs/README.md`](../spec/vectors/progs/README.md) | rewritten |
| [`spec/vectors/rerelease/README.md`](../spec/vectors/rerelease/README.md) | already plain |
| [`spec/vectors/scenario/README.md`](../spec/vectors/scenario/README.md) | already plain |
| [`spec/vectors/trace/README.md`](../spec/vectors/trace/README.md) | rewritten |
| [`spec/vectors/vis/README.md`](../spec/vectors/vis/README.md) | rewritten |
| [`spec/vectors/vm/README.md`](../spec/vectors/vm/README.md) | rewritten |
| [`spec/vectors/wad3/README.md`](../spec/vectors/wad3/README.md) | rewritten |
| [`spec/vis.md`](../spec/vis.md) | rewritten |
| [`spec/vm.md`](../spec/vm.md) | rewritten |
| [`spec/wad2.md`](../spec/wad2.md) | rewritten |
| [`spec/wad3.md`](../spec/wad3.md) | rewritten |
| [`spec/wav.md`](../spec/wav.md) | rewritten |
| [`spikes/data/README.md`](../spikes/data/README.md) | already plain |
| [`spikes/data/ref-mac/acceptance-30683ba7.md`](../spikes/data/ref-mac/acceptance-30683ba7.md) | rewritten |
| [`spikes/data/ref-mac/bench-8ca2572e.md`](../spikes/data/ref-mac/bench-8ca2572e.md) | already plain |
| [`spikes/data/ref-mac/id1-frame-rate.md`](../spikes/data/ref-mac/id1-frame-rate.md) | rewritten |
| [`spikes/data/ref-mac/ref-mac-editor-view.md`](../spikes/data/ref-mac/ref-mac-editor-view.md) | already plain |
| [`spikes/data/ref-mac/ref-mac-editor.md`](../spikes/data/ref-mac/ref-mac-editor.md) | already plain |
| [`spikes/data/ref-mac/summary.md`](../spikes/data/ref-mac/summary.md) | already plain |
| [`spikes/ui-framework.md`](../spikes/ui-framework.md) | rewritten |
| [`spikes/vkquake-1.37-physics.md`](../spikes/vkquake-1.37-physics.md) | rewritten |
| [`test-assets.md`](../test-assets.md) | rewritten |
| [`testing.md`](../testing.md) | rewritten |
