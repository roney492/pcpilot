# Opus research agent (offline reliability research)

Read this when you want to find sentences that make PC Pilot do the wrong thing, or you are about to change a guard, the prompt examples or an eval set.

**What it is for.** The local model (1.5B) and the wording guards decide what PC Pilot does. This tool asks Claude Opus to write sentences that are likely to break that pipeline, runs them through the real model and guards, and sorts the misses into causes with a proposed fix. It makes what PC Pilot promises more reliable. It does not make the local model more capable, and it changes nothing by itself.

**Where it lives.** `tools/research/opus_research.py`. Output goes to `tools/research/out/` (git-ignored): `phrasings.jsonl`, `results.jsonl`, `report.md`.

```powershell
pip install anthropic                          # once; credentials: `ant auth login`, or ANTHROPIC_API_KEY
python tools\research\opus_research.py generate   # Opus writes phrasings (about 12 categories x 15)
$env:PCPILOT_MODEL = "$env:LOCALAPPDATA\pcpilot\model.gguf"   # read only
python tools\research\opus_research.py run        # real model + guards, dry run, scratch data folder, no network
python tools\research\opus_research.py triage     # Opus classifies the misses (model_slip, guard_gap, scope_gap, bad_expectation)
python tools\research\opus_research.py selftest   # the matching logic only
```

**What is sent to Claude** (steps `generate` and `triage` only): the public action list in the script, phrasings already in the repo (to avoid duplicates), and for triage the missed sentences with what PC Pilot answered. No files, paths, names or prefs.

**What to do with the report.** It is a proposal. A `SERIOUS` line (a sentence that expected nothing but made PC Pilot act) is a safety bug: fix the guard first (`llm.rs`), add the sentence to `EVAL` or `HELDOUT` (not `SHOTS`; held-out means not in the examples), run `--eval`, then the gate. A `scope_gap` is a possible new capability and a decision for the owner (see ARCHITECTURE.md, "How to add a new action"). `bad_expectation` lines are Opus being wrong; drop them. The sealed files (`cases.json`, `verify.ps1`) change only by the owner's `-Seal`, with the reason in the commit.

**Limits.** Opus can be wrong about what is "correct", so a person reads the report. The set is not a benchmark: it is regenerated each time and reflects what Opus thinks is tricky today.

**First run (2026-12-19).** A one-off pass with an Opus agent wrote 212 sentences; the results and what was fixed are in the commit message that adds this tool.
