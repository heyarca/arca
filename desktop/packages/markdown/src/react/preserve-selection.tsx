import { Component } from "react";
import type { ReactNode, RefObject } from "react";
import type { CanonicalMapping } from "../core/index.js";
import { captureSelection, restoreSelection } from "./selection.js";

type Props = {
  readonly root: RefObject<HTMLDivElement | null>;
  readonly mapping: CanonicalMapping | undefined;
  readonly marks: unknown;
  readonly children: ReactNode;
};
type Snapshot = ReturnType<typeof captureSelection>;

export class PreserveSelection extends Component<Props, object, Snapshot> {
  getSnapshotBeforeUpdate(previous: Props): Snapshot {
    const { root, mapping, marks } = this.props;
    return root.current && mapping && mapping === previous.mapping && marks !== previous.marks
      ? captureSelection(root.current, mapping) : null;
  }

  componentDidUpdate(_previous: Props, _state: object, snapshot: Snapshot) {
    if (snapshot && this.props.root.current) restoreSelection(this.props.root.current, snapshot);
  }

  render() { return this.props.children; }
}
