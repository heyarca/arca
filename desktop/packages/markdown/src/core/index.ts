export type * from "./types.js";
export { parse } from "./parse.js";
export { validateMarkdownLink } from "./links.js";
export { canonicalProjectionVersion, projectCanonical, projectVariant, toPlainText } from "./projection.js";
export {
  bindCanonical, renderedSelectionToMarkdownSpan, renderedSelectionToSpan,
  spanToRenderedRanges, verifyCanonicalSpan,
} from "./mapping.js";
