// Export stable ESM bindings for the production JSX transform so each JSX call
// does not need its own CommonJS namespace access and receiver unbinding.
import * as runtime from "react/jsx-runtime";

export const { Fragment, jsx, jsxs } = runtime;
