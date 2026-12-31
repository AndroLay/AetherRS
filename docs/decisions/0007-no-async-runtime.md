# 7. Threads and messages instead of an async runtime

**State:** accepted. Written down on 2027-01-01; it has been like that from the beginning.

## The problem

Some work takes long: the network, a disk, a program that doesn't answer. The desktop must not wait for it.

## The decision

No async runtime such as Tokio. A window belongs to a thread with a message loop, and Windows wakes that thread when something
happens. Work that can take long goes to another thread, which sends a message when it is done.

- For short work: `aether_core::background::aside`. The thread ends with the work.
- For work that goes on: `aether_core::background::Background`. It belongs to its feature and ends when that is switched off.
- An answer goes through `aether_core::sync::Mailbox`, never as a pointer in a message.

A window already needs a message loop. A runtime would be a second one beside it, with threads of its own that are there also when
nothing happens. The desktop has few things to wait for at the same time, not thousands.

## What it costs

- Steps that follow each other are written as messages, which is longer than `await`.
- Every thread needs a reason. The shell may have 10 of its own ([decision 3](0003-budgets-are-gates.md)).

## What was rejected

| Idea | Why not |
| --- | --- |
| Tokio or a similar runtime | More packages from outside, a larger program, and a second loop beside the one of Windows |
| Asking again and again with a timer | It wakes the processor although nothing changed |
