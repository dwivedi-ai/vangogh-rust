export const local = {
  id: "codex", label: "Codex", native: true, steering: true,
  nativeDefault: "codex-default", pinResolved: true, preferred: true,
  methods: {chatgpt: "ChatGPT"},
  login: {
    label: "Sign in to Codex", origin: "https://auth.openai.com", invalid: "Codex did not return an OpenAI sign-in URL.",
    pending: "Waiting for Codex. Finish signing in with OpenAI and return here.",
    elsewhere: "A Codex sign-in is in progress. Finish it in the original tab, or cancel and start again.",
  },
};
