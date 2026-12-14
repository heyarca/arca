import type { ComponentPropsWithRef, ReactNode } from "react";
import { Icon } from "./Icon";
import "../styles/search-field.css";

type SearchFieldProps = ComponentPropsWithRef<"input"> & {
  wrapperClassName?: string;
  leading?: ReactNode;
  trailing?: ReactNode;
  compact?: boolean;
};

export function SearchField({
  wrapperClassName, leading = <Icon name="search" />, trailing, compact, type = "search", ...input
}: SearchFieldProps) {
  return (
    <span className={wrapperClassName ? `search-field ${wrapperClassName}` : "search-field"} data-compact={compact || undefined}>
      <label>
        {leading}
        <input type={type} {...input} />
      </label>
      {trailing}
    </span>
  );
}
