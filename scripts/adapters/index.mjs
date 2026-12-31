import * as claude from './claude.mjs'
import * as codex from './codex.mjs'

export const launchers = new Map(Object.entries({ claude, codex }))
export const privateKeys = [...launchers.values()].flatMap(adapter => adapter.privateKeys ?? [])
