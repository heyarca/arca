export const vi = { fn: <T extends (...a: never[]) => unknown>(impl?: T) => impl ?? (() => undefined) };
