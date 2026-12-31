import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { once } from 'node:events'
import { cpSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'

// These are disposable executable peers. The child PATH contains no real
// agent binaries. Parse each invocation's config and actually run its stdio peer.
const fakeAgent = String.raw`#!/usr/bin/env node
const assert = require('node:assert/strict')
const fs = require('node:fs')
const { spawnSync } = require('node:child_process')
const argv = process.argv.slice(2)
const task = process.env.TASK
if (task) {
  // One task: take the options that keep the agent to vanGogh, then read the rest as usual.
  const take = (...args) => {
    const at = argv.findIndex((_, i) => args.every((arg, k) => argv[i + k] === arg))
    assert.ok(at >= 0, args.join(' ') + ' missing from ' + argv.join(' '))
    argv.splice(at, args.length)
  }
  const asked = argv.findIndex(arg => arg.startsWith(task))
  assert.match(argv[asked], /Nobody can answer questions/)
  argv.splice(asked, 1)
  if (process.argv[1].endsWith('/claude')) {
    for (const args of [['--print'], ['--strict-mcp-config'], ['--setting-sources', ''], ['--tools', ''],
      ['--allowedTools', 'mcp__vangogh_canvas']]) take(...args)
  } else {
    for (const args of [['exec'], ['--skip-git-repo-check'], ['--ignore-user-config'], ['--sandbox', 'read-only'],
      ['--config', 'features.shell_tool=false'], ['--config', 'features.apps=false']]) take(...args)
    argv[1] = argv[1].replace(/,default_tools_approval_mode="approve"\}$/, () => '}')
  }
}
const [flag, config, ...extra] = argv
assert.deepEqual(extra, [])
let server
if (process.argv[1].endsWith('/claude')) {
  assert.equal(flag,'--mcp-config')
  const json = JSON.parse(config)
  assert.deepEqual(Object.keys(json.mcpServers), ['vangogh_canvas'])
  server = json.mcpServers.vangogh_canvas
} else {
  assert.equal(flag,'--config')
  const [, cmd, args] = /^mcp_servers\.vangogh_canvas=\{command=(.+),args=(\[.*\])\}$/.exec(config)
  server = {command:JSON.parse(cmd),args:JSON.parse(args)}
}
assert.equal(fs.readFileSync(0,'utf8'), process.env.LOOKUP || task ? '' : 'interactive input')
if (!task) {
  assert.equal(fs.readFileSync('AGENTS.md','utf8'),'project instructions')
  assert.equal(fs.readFileSync('CLAUDE.md','utf8'),'Claude instructions')
  assert.equal(fs.readFileSync('.codex/config.toml','utf8'),'project config')
  assert.equal(fs.readFileSync('.claude/settings.json','utf8'),'{}')
}
assert.equal(process.env.HOME, process.env.EXPECTED_HOME)
assert.equal(process.env.ANTHROPIC_API_KEY, 'fixture')
assert.equal(process.env.VANGOGH_ANTHROPIC_API_KEY, undefined)
assert.equal(process.env.CLAUDE_ADAPTER_API_KEY, undefined)
const peer = spawnSync(server.command, server.args, {input:'hello',encoding:'utf8'})
assert.equal(peer.status,0,peer.stderr)
process.stdout.write(peer.stdout)
process.stderr.write('terminal error stream')
process.exitCode = 17
`
const fakeMcp = `#!/usr/bin/env node
const fs = require('node:fs')
process.stdout.write(JSON.stringify({cwd:process.cwd(),args:process.argv.slice(2),received:fs.readFileSync(0,'utf8')}))
`
// It notes how it was started and that its input closed, after the agent was done.
const fakeServer = `#!/usr/bin/env node
const fs = require('node:fs')
const note = line => fs.appendFileSync(process.env.HOME + '/server.log', line + '\\n')
note(JSON.stringify(process.argv.slice(2)))
if (process.env.BUSY) { console.error('cannot lock /ws, check for another server'); process.exit(1) }
process.stdin.resume().on('end', () => { note('stopped'); process.exit(0) })
if (!process.env.SLOW) console.log('INFO vangogh_server: listening on http://127.0.0.1:45678')
`

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), 'native-agent-'))
  t.after(() => rmSync(root,{recursive:true,force:true}))
  const bin = join(root,'bin')
  const project = join(root,'Checkout $HOME')
  const launcher = join(root,'scripts/native-agent.mjs')
  const explicit = join(bin,'mcp "native" $PATH')
  for (const sub of ['bin','scripts','target/debug','Checkout $HOME/.codex','Checkout $HOME/.claude']) {
    mkdirSync(join(root,sub),{recursive:true})
  }
  copyFileSync(fileURLToPath(new URL('./native-agent.mjs',import.meta.url)),launcher)
  cpSync(new URL('./adapters',import.meta.url),join(root,'scripts/adapters'),{recursive:true})
  symlinkSync(process.execPath,join(bin,'node'))
  for (const name of ['claude','codex']) writeFileSync(join(bin,name),fakeAgent,{mode:0o755})
  for (const peer of [explicit,join(root,'target/debug/vangogh-mcp')]) writeFileSync(peer,fakeMcp,{mode:0o755})
  for (const [name,body] of Object.entries({
    'AGENTS.md':'project instructions','CLAUDE.md':'Claude instructions',
    '.codex/config.toml':'project config','.claude/settings.json':'{}',
  })) writeFileSync(join(project,name),body)
  const env = {PATH:bin, HOME:root, EXPECTED_HOME:root, ANTHROPIC_API_KEY:'fixture',
    VANGOGH_ANTHROPIC_API_KEY:'private', CLAUDE_ADAPTER_API_KEY:'private'}
  const run = (...args) => spawnSync(process.execPath,[launcher,...args], {
    cwd: root, env, input:'interactive input', encoding:'utf8',timeout:5000,
  })
  const state = () => readdirSync(root,{recursive:true,withFileTypes:true}).map(entry => {
    const path = join(entry.parentPath,entry.name)
    return [path,entry.isFile() ? readFileSync(path,'utf8') : '']
  }).sort()
  return {project,explicit,run,state,root,launcher,env}
}

for (const agent of ['claude','codex']) {
  test(`${agent} keeps interactive control, project discovery and scoped MCP`, {skip:process.platform === 'win32'}, t => {
    const {project,explicit,run,state} = fixture(t)
    const initial = state()
    const base = [agent,'--cwd',project,'--project','PROJECT','--file','FILE']
    for (const custom of [false,true]) {
      const server = custom ? 'http://[::1]:8899' : 'http://127.0.0.1:7410'
      const nodes = custom ? ['--node','1:2','--node','2:6'] : []
      const result = run(...base,...(custom ? ['--mcp',explicit,'--server',server,...nodes] : []))
      assert.equal(result.status,17,result.stderr)
      assert.equal(result.stderr,'terminal error stream')
      assert.deepEqual(JSON.parse(result.stdout),{cwd:project,received:'hello',args:[
        '--server',server,'--project','PROJECT','--file','FILE','--mode','suggest',...nodes,
      ]})
      assert.deepEqual(state(),initial)
    }
  })
}

test('rejects remote endpoints, malformed scope and missing peers before starting an agent',
  {skip:process.platform === 'win32'}, t => {
    const {project,run,state} = fixture(t)
    const initial = state()
    const base = ['codex','--cwd',project,'--project','PROJECT','--file','FILE']
    for (const args of [
      ['codex'], [...base,'--node','1:4294967296'], [...base,'--node','invalid'],
      [...base,'--server','http://127.0.0.1.invalid'], [...base,'--server','http://user@localhost'],
      [...base,'--server','http://localhost/private'], [...base,'--mcp','missing'],
      [...base,'--print'], [...base,'--','exec'],
    ]) {
      const result = run(...args)
      assert.equal(result.status,1)
      assert.equal(result.stdout,'')
      assert.doesNotMatch(result.stderr,/terminal error stream|AssertionError/)
    }
    assert.deepEqual(state(),initial)
  })

test('lookup confirms the resolved project folder, pins loopback and refuses scope mismatches',
  {skip:process.platform === 'win32'}, t => {
    const {root,project,launcher,env,state} = fixture(t)
    const alias = join(root,'shortcut')
    symlinkSync(project,alias)
    const initial = state()
    const server = 'http://127.0.0.1:8193'
    const detail = {path:alias,id:'PROJECT',files:[{id:'FILE',projectId:'PROJECT'}]}
    function run({body=detail,tty=true,input='yes\n',redirected=false,agent='claude'} = {}) {
      // Install only inside the disposable launcher process. No server, DNS or
      // live agent is involved. Confirmation and native stdio use separate reads.
      const stub = `
        import assert from 'node:assert/strict'
        process.stdin.isTTY = process.stderr.isTTY = ${tty}
        globalThis.fetch = async (url,options) => {
          assert.equal(url,'${server}/api/projects/PROJECT')
          assert.equal(options.redirect,'error')
          assert.ok(options.signal)
          return { ok: true, redirected: ${redirected}, json: async () => (${JSON.stringify(body)}) }
        }
      `
      return spawnSync(process.execPath,[
        '--import','data:text/javascript,'+encodeURIComponent(stub), launcher,
        agent,'--project','PROJECT','--file','FILE','--server',server,'--node','2:8',
      ], {cwd:root,env:{...env,LOOKUP:'1'},input,encoding:'utf8',timeout:5000})
    }
    for (const agent of ['claude','codex']) {
      const result = run({agent})
      assert.equal(result.status,17,result.stderr)
      assert.ok(result.stderr.includes(JSON.stringify(project)))
      assert.ok(!result.stderr.includes(alias))
      assert.deepEqual(JSON.parse(result.stdout),{cwd:project,received:'hello',args:[
        '--server',server,'--project','PROJECT','--file','FILE','--mode','suggest','--node','2:8',
      ]})
    }
    for (const bad of [
      {input:'no\n'}, {input:''}, {tty:false}, {redirected:true},
      {body:{...detail,id:'OTHER'}}, {body:{...detail,files:[]}},
      {body:{...detail,files:[{id:'FILE',projectId:'OTHER'}]}},
      {body:{...detail,path:'relative'}}, {body:{...detail,path:'/tmp/\u001b[2J'}},
    ]) {
      const result = run(bad)
      assert.equal(result.status,1,result.stderr)
      assert.equal(result.stdout,'')
      assert.doesNotMatch(result.stderr,/terminal error stream|AssertionError|\u001b\[2J/)
    }
    assert.deepEqual(state(),initial)
  })

for (const agent of ['claude','codex']) {
  test(`${agent} does one task with vanGogh's tools alone, whether vanGogh is open or closed`,
    {skip:process.platform === 'win32'}, t => {
      const {root,launcher,env} = fixture(t)
      writeFileSync(join(root,'target/debug/vangogh-server'),fakeServer,{mode:0o755})
      const out = join(root,'pictures')
      const log = () => existsSync(join(root,'server.log')) ? readFileSync(join(root,'server.log'),'utf8') : ''
      const task = 'Design a "fern" screen; $HOME'
      function run(probe,args,more = {}) {
        rmSync(join(root,'server.log'),{force:true})
        // Never ask the vanGogh that may be open on this computer.
        const stub = `globalThis.fetch = async url => {
          if (!/^http:\\/\\/(127.0.0.1:7410|localhost:8193)\\/api\\/health$/.test(url)) throw new Error(url)
          ${probe}
        }`
        return spawnSync(process.execPath,['--import','data:text/javascript,'+encodeURIComponent(stub),
          launcher,agent,...args],{cwd:root,env:{...env,TASK:task,INIT_CWD:root,...more},input:'unread',encoding:'utf8',timeout:10000})
      }
      const open = `return {ok:true,json:async () => ({ok:true,version:'1'})}`
      const closed = `throw Object.assign(new TypeError('fetch failed'),{cause:{code:'ECONNREFUSED'}})`

      const alone = run(closed,[task,'--out','pictures','--workspace','ws'])
      assert.equal(alone.status,17,alone.stderr)
      assert.deepEqual(JSON.parse(alone.stdout),{cwd:out,received:'hello',args:[
        '--server','http://127.0.0.1:45678','--mode','suggest','--exports',out]})
      assert.equal(log(),JSON.stringify(['--port','0','--ai-off','--until-stdin-closes','--workspace',join(root,'ws')])+'\nstopped\n')

      const joined = run(open,[task,'--server','http://localhost:8193','--project','P','--file','F','--node','1:2'])
      assert.equal(joined.status,17,joined.stderr)
      assert.ok(joined.stderr.includes('http://localhost:8193'))
      assert.deepEqual(JSON.parse(joined.stdout),{cwd:root,received:'hello',args:[
        '--server','http://localhost:8193','--project','P','--file','F','--mode','suggest','--node','1:2','--exports',root]})
      assert.equal(log(),'','an open vanGogh is used as it is')

      for (const [probe,args,says,more] of [
        [closed,[task,'--server','http://localhost:8193'],/does not answer/],
        [closed,[task],/cannot lock \/ws/,{BUSY:'1'}],
        [open,[task,'--workspace','ws'],/its own workspace/],
        [`return {ok:true,json:async () => ({hello:1})}`,[task],/does not answer like vanGogh/],
        [open,[' '],/Usage/], [open,['--out','pictures'],/Usage/], [open,[task,'--node','1:2'],/Usage/],
        [open,[task,'--cwd',root],/Usage/], [open,[task,'more'],/Usage/],
        [open,['--project','P','--file','F','--workspace','ws'],/Usage/],
      ]) {
        const result = run(probe,args,more)
        assert.equal(result.status,1,JSON.stringify(args))
        assert.equal(result.stdout,'')
        assert.match(result.stderr,says)
        assert.doesNotMatch(result.stderr,/terminal error stream|AssertionError/)
      }
    })
}

for (const signal of ['SIGTERM','SIGKILL']) {
  test(`a server that is still starting stops with a launcher that gets ${signal}`, {skip:process.platform === 'win32'}, async t => {
    const {root,launcher,env} = fixture(t)
    writeFileSync(join(root,'target/debug/vangogh-server'),fakeServer,{mode:0o755})
    const closed = `globalThis.fetch = async () => {
      throw Object.assign(new TypeError('fetch failed'),{cause:{code:'ECONNREFUSED'}})
    }`
    const child = spawn(process.execPath,['--import','data:text/javascript,'+encodeURIComponent(closed),
      launcher,'claude','Design a fern'],{cwd:root,env:{...env,SLOW:'1'},stdio:'ignore'})
    const log = join(root,'server.log')
    const noted = async text => {
      for (let i = 0; i < 100; i++) {
        if (existsSync(log) && readFileSync(log,'utf8').includes(text)) return true
        await new Promise(done => setTimeout(done,50))
      }
      return false
    }
    assert.ok(await noted('--until-stdin-closes'))
    child.kill(signal)
    await once(child,'exit')
    assert.ok(await noted('stopped'))
  })
}
