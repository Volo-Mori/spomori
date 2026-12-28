import type { Route } from "../types";

export const router = $state<{
  stack: Route[];
  index: number;
}>({
  stack: [{ view: "home" }],
  index: 0,
});

export function currentRoute(): Route {
  return router.stack[router.index] ?? { view: "home" };
}

export function navigate(route: Route) {
  const truncated = router.stack.slice(0, router.index + 1);
  truncated.push(route);
  router.stack = truncated;
  router.index = truncated.length - 1;
}

export function goBack() {
  if (router.index > 0) router.index -= 1;
}

export function goForward() {
  if (router.index < router.stack.length - 1) router.index += 1;
}

export function canGoBack(): boolean {
  return router.index > 0;
}

export function canGoForward(): boolean {
  return router.index < router.stack.length - 1;
}
