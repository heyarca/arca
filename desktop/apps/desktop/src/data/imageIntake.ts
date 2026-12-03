import { MAX_IMAGE_BYTES } from "./attachments";

// What the providers accept as an image; anything else a Mac can show is converted before upload.
const NATIVE = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);
const CONVERTIBLE = /\.(heic|heif)$/i;
const LONGEST_SIDE = 3072;
const QUALITY = [0.88, 0.8, 0.7, 0.55];

export type DecodedImage = { width: number; height: number };
export type ImageCodec = {
  decode(file: File): Promise<DecodedImage>;
  encode(image: DecodedImage, width: number, height: number, quality: number): Promise<Blob | null>;
};

const bitmaps = new WeakMap<DecodedImage, ImageBitmap>();
const browserCodec: ImageCodec = {
  async decode(file) {
    const bitmap = await createImageBitmap(file);
    const image = { width: bitmap.width, height: bitmap.height };
    bitmaps.set(image, bitmap);
    return image;
  },
  async encode(image, width, height, quality) {
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    canvas.getContext("2d")!.drawImage(bitmaps.get(image)!, 0, 0, width, height);
    return new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", quality));
  },
};

const needsWork = (file: File) => {
  const type = file.type.toLowerCase();
  const heic = type === "image/heic" || type === "image/heif" || (!type && CONVERTIBLE.test(file.name));
  return heic || (type.startsWith("image/") && NATIVE.has(type) && file.size > MAX_IMAGE_BYTES && type !== "image/gif");
};

/// iPhone photos (HEIC) become JPEG and photos over the 10 MB image limit are scaled down until they
/// fit, so a pasted or dropped photo just works. A file that cannot be decoded goes on unchanged and
/// gets the usual "unsupported / too large" notice.
export async function prepareImages(files: File[], codec: ImageCodec = browserCodec): Promise<File[]> {
  return Promise.all(files.map(async (file) => {
    if (!needsWork(file)) return file;
    try {
      const image = await codec.decode(file);
      const scale = Math.min(1, LONGEST_SIDE / Math.max(image.width, image.height));
      let width = Math.max(1, Math.round(image.width * scale));
      let height = Math.max(1, Math.round(image.height * scale));
      for (let attempt = 0; attempt < 6; attempt++) {
        const blob = await codec.encode(image, width, height, QUALITY[Math.min(attempt, QUALITY.length - 1)]!);
        if (blob && blob.size > 0 && blob.size <= MAX_IMAGE_BYTES) {
          return new File([blob], file.name.replace(/\.[^.]+$/, "") + ".jpg", { type: "image/jpeg", lastModified: file.lastModified });
        }
        if (attempt >= QUALITY.length - 1) { width = Math.max(1, Math.round(width * 0.8)); height = Math.max(1, Math.round(height * 0.8)); }
      }
    } catch { /* fall through: the original is refused with its reason */ }
    return file;
  }));
}
