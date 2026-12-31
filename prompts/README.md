# Prompts

Every prompt Jupen uses. They are compiled into the app (`crates/jupen/src/pen.rs`), and the evals read the same files, so a change here changes both.

| Step | Files |
| --- | --- |
| Draft and polish | `write`, `polish`, `known`, `address` |
| Write to a coding agent, in one step without the polish | `agent`, added to `write` |
| Mark guesses | `annotate`, `marks`, `settle` |
| Ask one question | `ask` |
| Say how it reads, and where that is not what you said | `back`, `drift` |
| Refine on request | `refine` |
| Point out what an agent is about to say in the user’s name | `outgoing`, after `back` |
| Spoken input and spoken changes | `spoken`, `notes`, `revise` |
| Read their message, then answer | `read`, `subtext`, `reply` |
| Work out who it is for | `who`, `audiences.json` |
| Fixed terms and tone | `terms`, `learn`, `manner` |
| Sound like the user, from English they wrote | `samples` |
| Know what was just said in the same window | `earlier`, and `settled` for the checking steps |
| Read the chat around the text box | `around`, and `seen` for the checking steps |
| Learn from what the user changed afterwards | `edited` |
| For evals only | `plain` is the baseline, `intent` is our first long prompt, `marks-line` is the older way to ask for marks |

Users can edit their own copy of four of these in settings: draft, polish, revise and read. The others have to answer in a fixed format.

Before you change one, read [findings.md](../evals/findings.md). Longer prompts and extra writing rules mostly made things worse. Then run the matching script in [`evals/`](../evals/README.md) and put the numbers in the pull request.
