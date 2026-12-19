# PC Pilot developer docs

PC Pilot is a Windows and Ubuntu desktop app written in Rust. You type a request in plain words, and a small language model running on your own CPU (llama.cpp, compiled into the exe) turns it into one action from a fixed list. The model's output is forced into a strict JSON shape by a grammar, the app checks it against your Settings, and it asks you to confirm before anything happens. It is one egui window in one `.exe`, and the internet is used to download the model, and only if you switch on Ask Claude, to send text you have seen and approved.

| Page | Read this when... |
|---|---|
| [system-design.md](system-design.md) | you want the whole picture, or you are about to change the request flow, scheduling, persistence or a safety check. **Start here.** |
| [tech-stack.md](tech-stack.md) | you are setting up a build, adding a dependency, or asking why a tool or the model was chosen. |
| [coding-practices.md](coding-practices.md) | you are about to write code or open a pull request. |
| [testing.md](testing.md) | you want to run or extend the tests, the model eval, the verification harness or CI. |

Short pages for agents who are about to change something (each starts with "Read this when ..."):

| Page | Read this when... |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | you change how a sentence becomes an action, or add an action (it has the checklist). |
| [SAFETY.md](SAFETY.md) | you touch a guard, a confirm card, close apps, scheduling or the network. |
| [HARNESS.md](HARNESS.md) | you run the tests, the gate or the eval, or edit `harness/`. |
| [BUILD.md](BUILD.md) | you build, bump a version, release or touch CI. |
| [RESEARCH.md](RESEARCH.md) | you want to find sentences that break the model and guards, or you change a guard, the prompt examples or an eval set. |
| [LINUX.md](LINUX.md) | you touch the Linux build, or are checking it before a release. |
| [UI.md](UI.md) | you change the look, an icon, the window or the tray. |
| [VOICE.md](VOICE.md) | you touch anything about voice or the microphone (researched, in progress). |

Every page opens with a TL;DR, then an Overview, then the detail, so you can stop reading at any point.

Using the app: see the [main README](../README.md). The [PLAN.md](../PLAN.md) file is the original build plan and has drifted from the code. These docs describe what the code does now.
