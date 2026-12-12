/*
 * Select, ported from BoardUI (https://www.boardui.com/components/select), MIT licensed:
 * Copyright (c) 2026 Mertcan Dundar Esmergul (BoardUI). The full license is in BoardUI-MIT.txt.
 * Changes from BoardUI: Tailwind classes became plain CSS in styles/select.css on the app's tokens;
 * the chevron, scroll fade, label, menu recipe and outside-press hooks are folded into this file.
 */
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { CSSProperties, ReactNode, Ref, RefObject, UIEvent } from "react";
import {
  Button as AriaButton,
  I18nProvider,
  Label as AriaLabel,
  ListBox as AriaListBox,
  ListBoxItem as AriaListBoxItem,
  Popover as AriaPopover,
  Select as AriaSelect,
  SelectValue as AriaSelectValue,
} from "react-aria-components";
import type {
  ListBoxItemProps as AriaListBoxItemProps,
  SelectProps as AriaSelectProps,
  SelectValueRenderProps as AriaSelectValueRenderProps,
} from "react-aria-components";
import { useLanguage } from "../strings/language";
import "../styles/select.css";

export type SelectSize = "sm" | "md";
export type SelectVariant = "compact" | "comfortable";

const cx = (...names: (string | false | null | undefined)[]) => names.filter(Boolean).join(" ");

export interface SelectProps<T extends object> extends Omit<AriaSelectProps<T>, "children" | "className"> {
  /** Visible label above the trigger; React Aria wires it as the select's accessible name. */
  label?: ReactNode;
  /** Width and layout of the select. It hugs a flex row; the compact menu is at least as wide as the trigger. */
  className?: string;
  triggerClassName?: string;
  /** Classes for the open popover (e.g. constrain its width). */
  popoverClassName?: string;
  /** `md` (default) or `sm` for dense contexts. */
  size?: SelectSize;
  /** The open menu's density: `compact` (default) or the roomier `comfortable`. */
  variant?: SelectVariant;
  children: ReactNode;
  items?: Iterable<T>;
  /** Custom trigger content; defaults to the selected item's own content. */
  renderValue?: ReactNode | ((values: AriaSelectValueRenderProps<T>) => ReactNode);
  ref?: Ref<HTMLDivElement>;
}

/**
 * A button trigger and a non-modal listbox popover. Without `label`, pass `aria-label` or
 * `aria-labelledby`. `placeholder` shows until something is selected.
 */
export function Select<T extends object>({
  label, className, triggerClassName, popoverClassName, size = "md", variant = "compact", children, items, renderValue, ref, ...props
}: SelectProps<T>) {
  // Non-modal: a modal popover puts `overflow: hidden` on <html> and traps focus. Non-modal also turns
  // off React Aria's outside-press dismissal, so open state lives here and the hooks below restore it.
  const triggerRef = useRef<HTMLButtonElement>(null);
  const popoverRef = useRef<HTMLElement>(null);
  const [isOpen, setIsOpen] = useState(false);
  useDismissOnOutsidePress(isOpen, () => setIsOpen(false), [triggerRef, popoverRef]);
  // Pressing the trigger while open closes the popover instead of reopening it.
  const allowOpenChange = useTriggerToggle(isOpen, triggerRef);
  // React Aria's own strings and typeahead collation follow the app's language, not the system's.
  const { lang } = useLanguage();
  const zoom = usePageZoom(isOpen, triggerRef);
  return (
    <I18nProvider locale={lang === "ko" ? "ko-KR" : "en-US"}>
      <AriaSelect
        ref={ref}
        {...props}
        isOpen={isOpen}
        onOpenChange={(open) => allowOpenChange(open) && setIsOpen(open)}
        className={cx("select", label != null && "select-labelled", className)}
      >
        {({ isOpen }) => (
          <>
            {label != null && <AriaLabel className="select-label">{label}</AriaLabel>}
            <AriaButton ref={triggerRef} className={cx("select-trigger", `select-${size}`, triggerClassName)}>
              <AriaSelectValue className="select-value">{renderValue as never /* node or render prop */}</AriaSelectValue>
              <ChevronDownSmall className="select-chevron" data-open={isOpen || undefined} />
            </AriaButton>
            <AriaPopover ref={popoverRef} isNonModal offset={4} style={zoomed(zoom)}
              className={cx("select-popover", `select-${size}`, `select-${variant}`, popoverClassName)}>
              <SelectList items={items}>{children}</SelectList>
            </AriaPopover>
          </>
        )}
      </AriaSelect>
    </I18nProvider>
  );
}

/**
 * The listbox under its top scroll fade. It mounts with the popover, so every opening starts without
 * a fade, and a long list opens with its selected row centred (React Aria's own scroll on open does
 * not run for a pointer open; it still keeps the keyboard's row in view).
 */
function SelectList<T extends object>({ items, children }: { items?: Iterable<T>; children: ReactNode }) {
  const [fade, setFade] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const list = listRef.current;
    const selected = list?.querySelector<HTMLElement>('[role="option"][aria-selected="true"]');
    if (!list || !selected || list.scrollHeight <= list.clientHeight) return;
    // Layout offsets, not client rects: the panel is still scaled while it enters.
    const top = selected.offsetTop - list.offsetTop;
    list.scrollTop = top - (list.clientHeight - selected.offsetHeight) / 2;
  }, []);
  const onScroll = (event: UIEvent<HTMLElement>) => setFade(Math.min(1, Math.max(0, event.currentTarget.scrollTop) / FADE_DISTANCE));
  return (
    <div className="select-list-frame">
      <AriaListBox ref={listRef} items={items} onScroll={onScroll} className="select-list">{children}</AriaListBox>
      <div aria-hidden="true" className="select-fade">
        <div className="select-fade-blur" style={{ opacity: fade }} />
        <div className="select-fade-blur-near" style={{ opacity: fade }} />
        <div className="select-fade-surface" style={{ opacity: fade }} />
      </div>
    </div>
  );
}

/**
 * Settings → Text size zooms the page with CSS `zoom` on <html>. React Aria places the popover from
 * zoomed client rects but writes them as left/top/width inside that zoom, so they land scaled twice.
 * The panel's root cancels the page zoom; its content applies it again, so the menu matches the page.
 */
function usePageZoom(isOpen: boolean, triggerRef: RefObject<HTMLElement | null>) {
  const [zoom, setZoom] = useState(1);
  useLayoutEffect(() => {
    if (isOpen) setZoom(triggerRef.current?.ownerDocument.documentElement.currentCSSZoom ?? 1);
  }, [isOpen, triggerRef]);
  return zoom;
}

const zoomed = (zoom: number) => zoom === 1 ? undefined : { zoom: 1 / zoom, "--select-zoom": zoom } as CSSProperties;

/** Scroll distance, in px, over which the top fade ramps from 0 to 1. */
const FADE_DISTANCE = 24;

export interface SelectItemProps extends Omit<AriaListBoxItemProps, "children" | "className"> {
  className?: string;
  children?: ReactNode;
}

/** One option. Content is free-form; give `textValue` when it is not plain text, for typeahead. */
export function SelectItem({ className, children, ...props }: SelectItemProps) {
  return <AriaListBoxItem {...props} className={cx("select-item", className)}>{children}</AriaListBoxItem>;
}

/** BoardUI's 16×16 rounded 2px-stroke chevron. */
function ChevronDownSmall(props: { className?: string; "data-open"?: boolean }) {
  return (
    <svg viewBox="0 0 16 16" fill="none" aria-hidden="true" {...props}>
      <path d="M4 7L7.29289 10.2929C7.68342 10.6834 8.31658 10.6834 8.70711 10.2929L12 7" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
    </svg>
  );
}

/** Closes the popover when a pointerdown lands outside every ref, without swallowing that press. */
function useDismissOnOutsidePress(isOpen: boolean, onDismiss: () => void, refs: RefObject<HTMLElement | null>[]) {
  useEffect(() => {
    if (!isOpen) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (refs.some((ref) => ref.current?.contains(target))) return;
      onDismiss();
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => document.removeEventListener("pointerdown", onPointerDown, true);
  }, [isOpen, onDismiss, refs]);
}

/**
 * React Aria fires `onOpenChange(false)` and then `onOpenChange(true)` within one press on the trigger
 * of an open non-modal popover. This swallows that reopen, so the trigger toggles.
 */
function useTriggerToggle(isOpen: boolean, triggerRef: RefObject<HTMLElement | null>) {
  const suppressReopen = useRef(false);
  useEffect(() => {
    if (!isOpen) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!triggerRef.current?.contains(event.target as Node)) return;
      suppressReopen.current = true;
      // Only the very next open within this press may be swallowed.
      setTimeout(() => { suppressReopen.current = false; }, 400);
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => document.removeEventListener("pointerdown", onPointerDown, true);
  }, [isOpen, triggerRef]);
  return (next: boolean) => {
    if (next && suppressReopen.current) { suppressReopen.current = false; return false; }
    return true;
  };
}
