# Development ideas in PLUGIN.DESKTOP_MONITOR

← [Notes and Ideas](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

These are directions that the code and its history show. This page holds no to-do list. Roadmap items live only in the monorepo `roadmap.htm`.

## The computer as a set of devices

The commit of 2026-11-09 presents sound cards and screens as devices with controls. A change is proven by reading it back, and the result says old value and new value.

## History is cheaper than a stream of now

The timeline sends one post with a minute of changes every 30 seconds. Posts overlap, so a lost post loses little.

## A probe follows manifests

The PI tree topics must have a manifest that names this plugin. The tree is vendored from DATA.PI by `pi-tree/sync.py`. The same plugin serves a Raspberry Pi and a workstation.

## A frozen document shape

Readers key into the telemetry by path. The shape keeps each key that the Python probe wrote, and a test holds it.

*Part of APK.audio. MIT Licence.*
