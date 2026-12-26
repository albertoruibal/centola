# Review-loop prevention, detection, and ceilings

The review engine drives the model through tool-call rounds until it calls
`finish_batch` (`run_batch` in `crates/git-centola-agent/src/agent/engine/batch.rs`).
Left unguarded, that loop can stall: three real incidents (November–December
2026, all on Qwen4-35B-A3B served by llama.cpp) ran 224, 51, and 15 rounds —
the first searching for a method that does not exist in the repository at all,
with 504 `search_code` calls that all returned no matches.

This document describes the mechanisms that keep the loop bounded, in the order
they act: guidance the model sees up front, structural refusals, repetition
detectors, hard ceilings, and how the batch ends. Every threshold below is a
named constant in `agent/engine/guards.rs`, `engine/loop_utils.rs`, or
`agent/engine/budget.rs`.

## How the incidents shaped this

Each incident produced a different failure shape, and each shape got its own
mechanism:

| Incident | Rounds | Shape | Caught by |
| --- | --- | --- | --- |
| rev1a25f8b8a211 | 224 | identical search round repeated for hours | round-signature cycle detection |
| rev1a26027cc601 | 51 | one exhausted search, re-run rephrased | signature occurrence cap |
| rev1a2604162a21 | 15 | `read_file` with typo'd paths, 16/19 failures | failure hints (path suggestions) |

Two live-replay lessons from those incidents carried into the design:

- **A settled loop ignores advice.** Replaying the 224-round poison tail
  against the live service with different "budget" clauses added to the system
  prompt produced identical loop rounds in every variant — the attractor simply
  does not react to prompt text once it has formed. Prompt guidance matters for
  *fresh* batches; it cannot break a loop that already exists.
- **Sampling cannot fix it.** Temperature, repetition penalties, and DRY were
  A/B-ed against a poisoned conversation and none of them dissolved the
  attractor. Only changing the feedback (hint wording, refusals) or cutting the
  loop does.

## Guidance — what the model reads before round 1

The system prompt (`build_system_prompt`) carries the review task, the batch's
file list and diffs, and two pieces of loop guidance:

- A **search-budget clause**: several no-match searches on a topic mean the
  code is not in this repository — stop, do not re-run rephrased, move to the
  next topic, and call `finish_batch` when nothing remains. This steers a fresh
  batch away from the zero-result attractor before the engine cap ever fires;
  live replay showed it is harmless on healthy exploring (10 clean rounds, no
  loop).
- The wrap-up contract: report every finding with `add_comment` as soon as it
  can be substantiated, and call `finish_batch` when done — never end with a
  prose review.

## Structured refusal — prevention the loop cannot ignore

After `MAX_EMPTY_SEARCHES` (8) `search_code` results that returned no matches
in one batch, every further `search_code` call is **refused without running
git** (`empty_search_budget_output`). The refusal tells the model that further
searching will not help — the target is not in the repository — and to inspect
the listed files or call `finish_batch`.

Why engine-side refusal rather than more prompt text, since the replay above
proves text cannot break a settled loop:

- it is deterministic: there is no wording to argue with, the tool simply does
  not run;
- the refusal arrives as the *newest* tool message every round, so
  `prune_messages` (which condenses older tool results on long conversations)
  can never erase it — a hint riding an old message can be truncated away;
- live replay of the refusal on the incident tail: the model made **zero**
  further search attempts in the five following rounds, while a control arm
  fed plain no-match results searched twice more.

Counting is by result text (a miss result starts with `(no matches for `), so
only genuinely empty searches burn the budget — a search that finds the code
never counts, no matter how many searches run. A batch paused for a loop and
manually resumed restarts its search budget on purpose: the operator explicitly
asked for another try.

## Repetition detectors — detection

Every round's tool calls are summarized into a **round signature** (sorted
`name + serialized-args` pairs). Three detectors work on the recent-signatures
window:

1. **Duplicate-call hint** (`seen_calls`): an exact call that already ran gets
   its result repeated plus a hint that forbids repeating *and rephrasing* the
   same concept — the incident taught that "use different arguments" in the
   hint produces exactly that, two hundred rounds of it.
2. **Cycle detection** (`repeats_cycle`): the window's tail matching a block of
   period `1..=MAX_REPEAT_PERIOD` (3) repeated `MAX_REPEAT_ROUNDS + 1` (4)
   times fires the guard. This catches alternation (A/B/A/B — a plain
   previous-round comparison can never see it).
3. **Occurrence cap** (`signature_occurrences` > `MAX_SIGNATURE_OCCURRENCES`,
   3): any signature appearing more than three times anywhere in the sliding
   window of 12 rounds. This catches *wandering* cycles whose period exceeds
   the cyclic check (A B C D A B E …), which the periodicity check cannot
   represent.

No-tool-call rounds get nudges (`MAX_NUDGES`, 2) that distinguish truncation
(`finish_reason=length` gets a truncation-specific nudge) from repetition.
A `read_file` that misses gets worktree-file-backed path suggestions with
bounded Levenshtein scoring, so bare typo failures teach the model something.

## Hard ceilings — the last escape

The signature guards only fire when rounds repeat. A slowly morphing loop whose
rounds never repeat has no signature to catch, so the batch also carries two
absolute budgets (`batch_limits_hit`):

- `MAX_BATCH_ROUNDS` = 40 tool-call rounds per batch;
- `MAX_BATCH_LLM_MS` = 15 minutes of accumulated LLM time per batch, derived
  from the prompt journal (`record_llm_ms`), so a resumed batch keeps its spent
  time instead of restarting the clock.

Past either limit every remaining round is a **report-or-finish round**:

- the request keeps the tool schema but sets `tool_choice: "required"`, forcing
  a tool call (opencode's max-steps asks for a text summary instead; live
  replay on rev1a2618177971 showed this model family answers that ask with a
  prose summary while its findings sit unreported — `tool_choice: "required"`
  made the identical situation emit `add_comment` immediately);
- every shared worktree tool (`read_file`, `search_code`, `list_files`,
  `git_log`, `show_commit`, `write_file`, `edit_file`, and `bash`) is refused
  in-process without running it, so the forced call can only bank a
  finding or finish the batch;
- prose answers burn a report attempt; after `MAX_CAPPED_ROUNDS` (3) the batch
  ends with whatever is banked — Done when findings exist, Paused otherwise,
  never discarding the batch without its reported findings.

## Exploratory budgets — prevention before detection

Three budgets refuse tool calls *before* they can feed an attractor. Each is
deterministic and prune-survivable: the refusal lands in the newest tool
message every time, and there is no wording for a settled loop to argue with.

- **No-match search budget** (`MAX_EMPTY_SEARCHES` = 8): after eight
  zero-result `search_code` calls in a batch, further searches are refused
  without running git (rev1a25f8b8a211 shape).
- **Typo-read budget** (`MAX_TYPO_READ_RETRIES` = 4): failed paths are tracked
  with their full suggestion output. A genuinely new path is always executed,
  and so is a path that earlier suggestions offered — but once four reads of
  typo variants of already-failed paths have failed, further close variants
  are refused with the exact real paths restated (rev1a2618177971 shape: 31
  read failures across 17 spellings of one file while ignoring verbatim
  suggestions).
- **Budget guidance in the system prompt** asks the model to stop re-searching
  a topic after several misses; cheap to comply with, never load-bearing.

## How a batch ends

When a detector or a ceiling fires, the ending follows one rule — **never drop
findings that are already reported**:

| Situation | Ending |
| --- | --- |
| Loop fires, comments already banked | one wrap-up nudge (`MAX_WRAPUP_NUDGES` = 1, "report what you found or call `finish_batch`"); a further loop ends the batch as Done |
| Loop fires, no comments | batch Paused with `stalled_batch` set, for manual resume |
| Round/time ceiling hit | up to `MAX_CAPPED_ROUNDS` report-or-finish rounds, then Done if comments exist, Paused otherwise |
| Wrap-up nudge ignored, model keeps looping | Done with the batch's comments |

Done-with-comments is deliberate: pausing a review that already carries seven
findings punishes the model's inability to stop calling tools by hiding the
work it did. Pausing with no findings keeps an empty review from being quietly
reported as finished.

The engine-side stack in the worst case now bounds a runaway batch at roughly
13 rounds: 8 misses before search refusal, a few further rounds until a
signature guard or the wrap-up path ends it — versus 224 rounds in the first
incident.

## Timeouts and failed requests

Completion requests have a 1-hour timeout (`COMPLETION_TIMEOUT` in
`crates/git-centola-ai/src/ai.rs`).
Streaming responses use the timeout as an idle read deadline, not a total
duration cap: the shared AI client bounds connection setup and each read, and
a response that keeps emitting chunks may run longer while still making
progress. Non-streaming responses and waiting for headers keep a total
deadline.

When a request fails, the prompt step stays in the model log with its elapsed
duration, error message, and any output streamed before the failure instead of
being deleted. Failed time counts toward `llmDurationMs` and the batch LLM
budget. Resuming the review replaces the failed step entry with the retry, so
the log keeps one row per step while still showing what went wrong.

## Changing any of this

The rules that produced the current design:

- **Replay before rewording.** Any change to guard thresholds, hint text, or
  wrap-up wording must first be replayed against the live llama.cpp service on
  the incident conversation (recipe: `.hermes` agent skill `centola`,
  `references/model-loop-replay.md` — poison-tail seed, incident-canned tool
  results, seed-free sampling). A/B result first, TDD after: script the
  incident shape in the in-file harness and assert on job state and prompt
  journal (`pauses_on_a_wandering_tool_loop`,
  `refuses_searches_after_the_no_match_budget`,
  `wraps_up_after_the_round_cap_even_without_repeats` are the reference tests).
- **Wording forbids the strategy, not the instance.** Hints must say what not
  to keep doing in general (rephrasing the same concept), not just "don't
  repeat that exact call".
- **Prefer mechanisms that survive pruning.** On long conversations old tool
  results are condensed or dropped. Guidance that lives in fresh tool results,
  in the system prompt (which is refitted each request), or in engine behavior
  is durable; guidance that lives in old messages is not.
