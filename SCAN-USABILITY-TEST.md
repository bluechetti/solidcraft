# Scan to CAD: usability test with a real worn part (2026-12-01)

A protocol for watching people turn one scanned part into CAD in SolidCraft, to find where what
they expect and what the app does part ways. Not yet run: the first session is a pilot (see the
end). Findings go into SCAN-PLAN.md as ranked rows, not into this file.

The method in one line: before each task the person says what they expect, after it they say
whether that happened. Each gap between the two is one finding.

## The part

One worn cast or machined bracket, 80 to 150 mm, that a person could plausibly need a
replacement for. Every feature is there to force a decision:

| Feature on the part | What it probes |
|---|---|
| A mating face worn or rounded, one dinged corner | "As scanned" or "as designed": who decides, and can the person tell which they got |
| Fillets of 2 or 3 radii, one blending into wear | Is a fillet a feature with a radius, or surface? |
| 4 mounting holes on a pattern; one worn oval, one partly hidden in the scan | Nominal sizes, pattern spacing, filling of holes |
| One counterbore or threaded hole | What a scan cannot see, and whether the app says so |
| Near symmetry broken by the damage | Whether alignment and symmetry are trusted |

On the table: the part itself, callipers, a radius gauge, the bolts that fit it. The person may
measure whenever they like; note when they reach for the callipers and what they do with the number.

## The scan

- One STL of the part, as a scanner gives it: noise left in, one floating fragment, the hidden
  hole unfilled, the part lying at an angle. Units as exported (if the scanner writes metres,
  leave that: it is part of the test).
- Before the sessions, run the whole flow on it yourself and keep the result as the reference:
  what Scan to CAD's verdict says, which places it leaves open, the deviation figures. A finding
  is a gap in what the person expected, not a bug met for the first time during a session.
- A second design file with a staged wrong result for task 7: a cylinder fitted to the worn hole
  at the wrong size, saved after the fit.

## People

6 to 8, one at a time, 60 minutes, thinking aloud, screen and voice recorded.

| Group | How many | Why |
|---|---|---|
| Mechanical CAD users new to scans | 3 | Expect features and a timeline |
| People who reverse engineer from scans | 2 or 3 | Bring habits from other tools; say what they expect in their own words, never ask them to show another app |
| Hobbyists (3D printing, repairs) | 2 | Expect one button |

Ask each beforehand: which CAD they use, whether they have used a scan before, and what they
would call this job. Their word for it is data.

## Rules for the person running it

- Give goals, never tool names. Write down the person's word for each tool before they find ours.
- Before each task: "What do you expect to happen, and what would a good result look like?"
  After: "Was that what you expected?"
- Before explaining anything: "What do you think it did?"
- Stuck: say nothing for 2 minutes. Then one hint at a time, in this order, and note which was
  needed: the goal again; the area of the window; the control itself.
- A crash or a hang is recorded and the session goes on from the saved step. Do not apologise
  for the app or defend it.

## Opening words (2 minutes)

"This is a test of the app, not of you. There are no wrong answers. Please say what you are
thinking as you go, above all when something surprises you. I may not answer questions until the
end. This part needs a replacement; here is a scan of it."

## Tasks

| # | Time | Say | Watch for |
|---|---|---|---|
| 1 | 5 | "Here is the scan, already open. Tell me what you would do first, then do it." | One button or stages? Do they notice the size is wrong, the fragment, the tilt? Do they look for cleaning before fitting? |
| 2 | 15 | "Make a solid model of a replacement that bolts on in place of this one." | Scan to CAD or by hand? What they make of the verdict and its open places. Whether the wait feels long, and what they think is happening during it. Whether they keep or discard the first body |
| 3 | 8 | "The bolts are M6 and the holes are on a known pattern. Make the model right." | Do they expect holes at nominal size, patterned, editable in a table? Where they try to type the callipered size. What they expect of the oval hole and the hidden one |
| 4 | 8 | "The original face was flat. The replacement's should be too." | Do they expect the app to restore the design or copy the wear? Can they tell which it did? How they ask for the other |
| 5 | 6 | "Change the large fillet to 5 mm." | Is the fillet a feature they can edit, or baked in? Where they look for its radius (the timeline, the face, a measure tool) |
| 6 | 8 | "Would you send this to be machined? Show me why, or why not." | Do they find the deviation check unprompted? How they read missing against extra material, the tolerance, pass and fail. Whether the worn places showing as "out" reads as an error or as correct |
| 7 | 5 | Open the staged file. "Something is wrong with one hole. Put it right." | Undo, refit that one place, or start over? Can they find which step made it? |

After each task, three numbers on the sheet: done alone, with a hint (which), or not; time; and
"How sure are you the result is right?" from 1 to 7. In task 6 ask the last one twice, before
and after they see the deviation.

## The sheet, one row per event

| Column | What goes in it |
|---|---|
| Task, time in the recording | |
| Expected | The person's words, before |
| Happened | What the app did |
| First click | Where they went first |
| Kind | Words (our name against theirs) · Model (what the app thinks the part is) · Feedback (cannot tell what happened) · Control (cannot overrule it) · Trust (does not believe a right result, or believes a wrong one) · Speed |
| Weight | 1 noticed it · 2 slowed · 3 needed a hint · 4 failed, or left with a wrong model believing it right |

A person leaving sure of a wrong model is always a 4.

## Closing questions (5 minutes)

- "What surprised you most?"
- "Where did the app decide something you wanted to decide?"
- "What would you check before trusting the model?"
- "What would you call what you just did, and each step of it?"

## Afterwards

- The same day: fill the sheet from the recording, with stills at each finding.
- After all sessions: one table, a row per finding, with how many people met it. Order by weight
  times people. Three or more people, or any 4, becomes a row in SCAN-PLAN.md with its **Test:**
  line; the rest are listed once below that table and left.
- Compare with the ranks already there: a finding that an open rank would remove is noted on
  that rank, not added again.

## Pilot

One session first, with someone who has not seen the scan tools, to answer only these:

- Do the seven tasks fit in 60 minutes? If not, task 5 or 7 goes.
- Does the part really raise the wear and fillet questions, or does the app settle them unseen?
- Is any task's wording giving away a tool's name?

The pilot's findings count only if nothing in the protocol changes afterwards.
