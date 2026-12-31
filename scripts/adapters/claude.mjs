const config = (command, args) => JSON.stringify({ mcpServers: { vangogh_canvas: { command, args } } })
export const argsFor = (command, args) => ['--mcp-config', config(command, args)]
// One task without a terminal: vanGogh's tools and no others, and none of the person's own servers,
// hooks or settings. Nobody could answer their questions.
export const taskArgs = (command, args, task) => ['--print', task, ...argsFor(command, args),
  '--strict-mcp-config', '--setting-sources', '', '--tools', '', '--allowedTools', 'mcp__vangogh_canvas']
export const privateKeys = ['VANGOGH_ANTHROPIC_API_KEY', 'CLAUDE_ADAPTER_API_KEY']
