// TOML basic strings and arrays accept JSON quoting for these arguments.
const server = (command, args, more = '') => ['--config',
  `mcp_servers.vangogh_canvas={command=${JSON.stringify(command)},args=${JSON.stringify(args)}${more}}`]
export const argsFor = (command, args) => server(command, args)
// One task without a terminal: vanGogh's tools, already approved, and no shell, apps or own servers.
export const taskArgs = (command, args, task) => ['exec', '--skip-git-repo-check', '--ignore-user-config',
  '--sandbox', 'read-only', '--config', 'features.shell_tool=false', '--config', 'features.apps=false',
  ...server(command, args, ',default_tools_approval_mode="approve"'), task]
