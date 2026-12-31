// Give the minifier named bindings for frequently-used React exports.
// React remains the fully shared package, including its other exports.
import * as React from "react";
export { default } from "react";
export * from "react";
export const {
  useState, useEffect, useMemo, useRef, useCallback, useLayoutEffect,
  useId, useSyncExternalStore, useContext, createContext, createElement, forwardRef, memo,
} = React;
