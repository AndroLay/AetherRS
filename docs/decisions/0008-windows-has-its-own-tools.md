# 8. No copies of the tools that manage Windows

**State:** accepted on 2026-12-31, in the code since 0.8.0.

## The problem

AetherRS had a program called *System Tools*. At first it had its own Device Manager, Services, Registry Editor, and Event Viewer.
Later it only opened the tools of Windows. People know those already, and a second place for them was confusing.

## The decision

*System Tools* was removed. Start finds the tools of Windows and opens them, also as administrator.

AetherRS still replaces what people use every day, such as File Explorer, Task Manager, or Photos. There the program of Windows
stays on the PC, and a switch in Settings brings it back.

## What it costs

These tools look like Windows and not like AetherRS.

## What was rejected

Keeping the program as a list of links. Start does that already, with a search.
