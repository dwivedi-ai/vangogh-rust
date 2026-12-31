const sources = [
  { value: "anthropic", label: "Existing Claude Code API key" },
  { value: "temporary", label: "Temporary Console key" },
  { value: "bedrock", label: "Amazon Bedrock" },
  { value: "vertex", label: "Google Cloud" },
  { value: "foundry", label: "Microsoft Foundry" },
];

function Setup() {
  return <details>
    <summary>Set up Claude Code</summary>
    <p>vanGogh runs the installed Claude Code CLI. It uses your existing personal sign-in.
      Your <a href="https://support.claude.com/en/articles/15036540" target="_blank" rel="noopener noreferrer">plan limits</a> and
      usage credit settings apply.</p>
    <p>Optional API and cloud requests are billed to the selected account. Use a Console key,
      <code>apiKeyHelper</code>, <code>ANTHROPIC_API_KEY</code> or a supported cloud provider.
      Never paste sign-in tokens here.</p>
  </details>;
}

export const bridge = {
  id: "claude-adapter", label: "Claude Code", native: true,
  nativeDefault: "claude-default", replay: "outcomes", explicit: true,
  login: { label: "Open Claude Code sign-in in your browser", pending: "Finish signing in to Claude Code in your browser.", managed: true },
  methods: { subscription: "Claude subscription", api_key_helper: "Claude Code key helper" },
  setup: Setup,
  billing: {
    help: <span>The local server passes this key to Claude Code. It keeps the key in memory until you disconnect or restart.
            Use a key from <a href="https://platform.claude.com/settings/keys" target="_blank" rel="noopener noreferrer">Claude Console</a>.</span>,
    sources, temporarySource: "temporary", keySource: "anthropic", keyLabel: "Temporary Anthropic Console API key",
    validate: (key: string) => /^sk-ant-api[!-~]{14,1014}$/.test(key) ? null : "Enter an Anthropic Console API key. Subscription credentials cannot be used here.",
  },
};
export const direct = { id: "anthropic", label: "Anthropic API", explicit: true, operatorDefault: true };
