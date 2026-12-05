import { useEffect, useRef, useState } from "react";
import { formatSize, type ComposerAttachment } from "../data/attachments";
import type { ChatAttachment } from "../data/contract";
import { useLanguage } from "../strings/language";
import { Icon } from "./Icon";

/** The files waiting above the composer (T3 ComposerAttachmentStrip): thumbnails, file chips, ×. */
export function AttachmentStrip({ items, onRemove }: { items: ComposerAttachment[]; onRemove?: (key: string) => void }) {
  const { t } = useLanguage();
  return <ul className="attach-strip" aria-label={t("attachments")}>
    {items.map((item) => <li key={item.key} className="attach-tile" data-kind={item.type}>
      {item.previewUrl ? <img src={item.previewUrl} alt={item.name} /> : <FileChip name={item.name} size={item.file.size} />}
      {onRemove && <button type="button" className="attach-remove" aria-label={t("attachRemove").replace("{name}", item.name)}
        title={t("attachRemove").replace("{name}", item.name)} onClick={() => onRemove(item.key)}><Icon name="close" /></button>}
    </li>)}
  </ul>;
}

function FileChip({ name, size }: { name: string; size: number }) {
  return <span className="attach-file"><Icon name="note" /><span><strong>{name}</strong><small>{formatSize(size)}</small></span></span>;
}

/** Files on a sent message: image thumbnails open larger; other files show name and size. */
export function MessageAttachments({ items, src }: { items: ChatAttachment[]; src: (item: ChatAttachment) => string | undefined }) {
  const { t } = useLanguage();
  const [open, setOpen] = useState<{ url: string; name: string } | null>(null);
  return <>
    <ul className="message-attachments" aria-label={t("attachments")}>
      {items.map((item) => {
        const url = item.type === "image" ? src(item) : undefined;
        return <li key={item.id} data-kind={item.type}>
          {url ? <button type="button" className="message-image" aria-label={t("attachOpen").replace("{name}", item.name)}
            onClick={() => setOpen({ url, name: item.name })}><img src={url} alt={item.name} /></button>
            : <FileChip name={item.name} size={item.sizeBytes} />}
        </li>;
      })}
    </ul>
    {open && <ImagePreview {...open} onClose={() => setOpen(null)} />}
  </>;
}

export function ImagePreview({ url, name, onClose }: { url: string; name: string; onClose: () => void }) {
  const { t } = useLanguage();
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => { dialog.current?.showModal(); }, []);
  return <dialog ref={dialog} className="image-preview" aria-label={name} onClose={onClose}
    onClick={(event) => { if (event.target === event.currentTarget) dialog.current?.close(); }}>
    <img src={url} alt={name} />
    {/^https?:/.test(url) && <a className="image-preview-save changed-action" href={url} download={name}>{t("imageSave")}</a>}
    <button type="button" className="icon-button subtle image-preview-close" aria-label={t("closeSheet")} onClick={() => dialog.current?.close()}><Icon name="close" /></button>
  </dialog>;
}
