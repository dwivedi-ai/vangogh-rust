#!/usr/bin/env node
// This process only supplies a canvas MCP server. The interactive CLI owns
// the terminal, native tools, approvals, discovery and conversation.
// With a task it runs the CLI once, without a terminal, and starts vanGogh if it is closed.
import { spawn } from 'node:child_process'
import { accessSync, constants, mkdirSync, realpathSync, statSync } from 'node:fs'
import { constants as os } from 'node:os'
import { dirname, isAbsolute, join, resolve } from 'node:path'
import { createInterface } from 'node:readline'
import { fileURLToPath } from 'node:url'
import { launchers, privateKeys } from './adapters/index.mjs'
import { parseArgs } from 'node:util'

const names = [...launchers.keys()].join('|')
const usage = `Usage: pnpm native-agent <${names}> "TASK" [--out FOLDER] [--project ID] [--file ID]
       pnpm native-agent <${names}> --project ID --file ID [--cwd FOLDER]
  [--node SESSION:COUNTER ...] [--server http://127.0.0.1:7410] [--mcp PATH]

With a TASK, the installed CLI does it and ends, asking nothing, for example
  pnpm native-agent claude "Design a plant care app's home screen and save it as fern.png"
It has vanGogh's tools only. It saves pictures in --out (default: this folder) and replaces no
file of yours. Its design waits for your review in vanGogh. If vanGogh is closed it runs for as long
as the task takes, on your workspace or on --workspace FOLDER.

Without a TASK, run the interactive CLI with vanGogh canvas suggestions.
Omit --cwd to look up the project folder and confirm it in your terminal. Start vanGogh first.

--project and --file keep the agent to that project or file. Repeat --node to scope canvas changes.
The executables default to target/debug/vangogh-mcp and the vangogh-server next to it.`

function serverOrigin(value) {
  const url = new URL(value)
  const loopback = ['localhost', '[::1]'].includes(url.hostname) || /^127\.\d+\.\d+\.\d+$/.test(url.hostname)
  if (!loopback || url.protocol !== 'http:' || url.username || url.password ||
      url.pathname !== '/' || url.search || url.hash || url.port === '0') {
    throw new Error('--server requires a loopback HTTP origin without credentials or a path')
  }
  return url.origin
}

function executable(path, hint) {
  try {
    accessSync(path, constants.X_OK)
    if (!statSync(path).isFile()) throw new Error()
  } catch {
    throw new Error(`Cannot execute ${path}. ${hint}`)
  }
  return path
}

async function answers(server) {
  try {
    const response = await fetch(`${server}/api/health`, { redirect: 'error', signal: AbortSignal.timeout(5000) })
    if (response.ok && (await response.json()).ok === true) return true
  } catch (error) {
    if (error.cause?.code === 'ECONNREFUSED') return false
  }
  throw new Error(`Something at ${server} does not answer like vanGogh. Check --server.`)
}

// vanGogh without an editor or an AI of its own, on a free port. It refuses a workspace that another
// one has open. It stops when its input closes, so also when this process is killed.
async function startServer(command, workspace, env) {
  const options = ['--port', '0', '--ai-off', '--until-stdin-closes', ...(workspace ? ['--workspace', workspace] : [])]
  const child = spawn(command, options, { env: { ...env, RUST_LOG: 'warn,vangogh_server=info', NO_COLOR: '1' } })
  const gone = new Promise(done => {
    child.once('close', done)
    child.once('error', done)
  })
  const stop = async () => {
    child.stdin.end()
    await gone
  }
  let said = ''
  const address = new Promise(found => {
    for (const stream of [child.stdout, child.stderr]) {
      stream.setEncoding('utf8').on('data', text => {
        said = (said + text).slice(-4000)
        const [, url] = /listening on (http:\/\/\S+)\s/.exec(said) ?? []
        if (url) found(url)
      })
    }
  })
  const server = await Promise.race([address, gone])
  if (typeof server !== 'string' || !server.startsWith('http')) {
    throw new Error(`vanGogh could not start.\n${said.trim()}`)
  }
  return { server, stop }
}

async function projectFolder(server, project, file, agent) {
  if (!process.stdin.isTTY || !process.stderr.isTTY) {
    throw new Error('Use a terminal to confirm the project folder or specify --cwd FOLDER')
  }
  const response = await fetch(`${server}/api/projects/${encodeURIComponent(project)}`, {
    redirect: 'error', signal: AbortSignal.timeout(5000),
  })
  if (!response.ok || response.redirected) throw new Error('Cannot load this project from vanGogh')
  const detail = await response.json()
  if (detail?.id !== project || !Array.isArray(detail.files) ||
      !detail.files.some(f => f?.id === file && f.projectId === project)) {
    throw new Error('The selected file does not belong to this project')
  }
  // Never display control characters or direction overrides from the server.
  const safe = path => typeof path === 'string' && isAbsolute(path) && !/[\p{Cc}\p{Bidi_Control}]/u.test(path)
  if (!safe(detail.path)) throw new Error('Invalid project folder returned by vanGogh')
  const cwd = realpathSync(detail.path)
  if (!safe(cwd) || !statSync(cwd).isDirectory()) throw new Error('Invalid resolved project folder')
  const input = createInterface({ input: process.stdin, terminal: false })
  process.stderr.write(`\n${agent} will use the local instructions and tools in ${JSON.stringify(cwd)}.\nStart in this folder with ${agent}? Type yes to continue: `)
  try {
    for await (const line of input) {
      if (line.trim().toLowerCase() === 'yes') return cwd
      break
    }
  } finally {
    input.close()
  }
  throw new Error('Launch cancelled')
}

async function launch() {
  const { values, positionals } = parseArgs({
    allowPositionals: true,
    options: {
      help: { type: 'boolean', short: 'h' },
      cwd: { type: 'string' },
      project: { type: 'string' },
      file: { type: 'string' },
      node: { type: 'string', multiple: true, default: [] },
      server: { type: 'string' },
      mcp: { type: 'string' },
      out: { type: 'string' },
      workspace: { type: 'string' },
    },
  })
  if (values.help) return console.log(usage)
  const [agent, task] = positionals
  const headless = positionals.length === 2
  const fits = headless ?
    task.trim() && !task.startsWith('-') && values.cwd === undefined && values.out !== '' && values.workspace !== '' &&
      (values.file || !values.node.length) :
    positionals.length === 1 && values.cwd !== '' && values.project && values.file &&
      values.out === undefined && values.workspace === undefined
  if (!launchers.has(agent) || !fits) throw new Error(usage)
  for (const id of [values.project, values.file]) {
    if (id !== undefined && !/^[\w][\w.-]*$/.test(id)) throw new Error('Expected a project ID and a file ID')
  }
  let server = serverOrigin(values.server ?? 'http://127.0.0.1:7410')
  const args = [...(values.project ? ['--project', values.project] : []),
    ...(values.file ? ['--file', values.file] : []), '--mode', 'suggest']
  for (const node of values.node) {
    if (!/^\d+:\d+$/.test(node) || node.split(':').some(part => Number(part) > 0xffffffff)) {
      throw new Error('--node requires a layer ID like 1:2')
    }
    args.push('--node', node)
  }
  const binary = process.platform === 'win32' ? 'vangogh-mcp.exe' : 'vangogh-mcp'
  const command = executable(values.mcp ? resolve(values.mcp) :
    fileURLToPath(new URL(`../target/debug/${binary}`, import.meta.url)),
  'Build with cargo build -p vangogh-mcp or pass --mcp PATH.')
  const env = { ...process.env }
  for (const key of ['VANGOGH_ADAPTER_KEY', 'VANGOGH_SECRET', 'VANGOGH_SECRET_KEYS', ...privateKeys]) delete env[key]
  const adapter = launchers.get(agent)
  if (!headless) {
    const cwd = values.cwd ? realpathSync(values.cwd) : await projectFolder(server, values.project, values.file, agent)
    if (!statSync(cwd).isDirectory() || realpathSync(cwd) !== cwd) throw new Error('Check the selected project folder')
    process.exitCode = await run(agent, adapter.argsFor(command, ['--server', server, ...args]), { cwd, env, stdio: 'inherit' })
    return
  }

  // pnpm runs scripts in the package's folder and names the person's own here.
  const from = path => resolve(process.env.INIT_CWD ?? '.', path)
  const out = from(values.out ?? '.')
  mkdirSync(out, { recursive: true })
  let stop
  if (!await answers(server)) {
    if (values.server) throw new Error(`vanGogh does not answer at ${server}. Start it, or leave out --server.`)
    const binary = executable(join(dirname(command), process.platform === 'win32' ? 'vangogh-server.exe' : 'vangogh-server'),
      'Build with cargo build -p vangogh-server.');
    ({ server, stop } = await startServer(binary, values.workspace && from(values.workspace), env))
  } else if (values.workspace) {
    throw new Error(`vanGogh is open at ${server} with its own workspace. Close it, or leave out --workspace.`)
  }
  try {
    console.error(stop ? 'vanGogh was closed, so it runs until this task is done.' : `Watch it work in vanGogh at ${server}`)
    const brief = `${task}\n\nWork in vanGogh with its tools. Nobody can answer questions while you work, so decide yourself. At the end name the design file and any pictures you saved.`
    const options = adapter.taskArgs(command, ['--server', server, ...args, '--exports', out], brief)
    process.exitCode = await run(agent, options, { cwd: out, env, stdio: ['ignore', 'inherit', 'inherit'] })
  } finally {
    await stop?.()
  }
}

/** Run the CLI and give its exit code. */
function run(agent, options, settings) {
  const child = spawn(agent, options, settings)
  // Terminal interrupts already reach the foreground process group. Let the
  // CLI decide whether Ctrl+C cancels the current task or ends the session.
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) {
    process.on(signal, () => {
      if (signal !== 'SIGINT' || !process.stdin.isTTY) child.kill(signal)
    })
  }
  return new Promise(done => {
    child.once('error', error => {
      console.error(`Could not start ${agent} from PATH. ${error.message}`)
      done(1)
    })
    child.once('exit', (code, signal) => done(code ?? (128 + os.signals[signal])))
  })
}

try {
  await launch()
} catch (error) {
  console.error(error.message)
  process.exitCode = 1
}
