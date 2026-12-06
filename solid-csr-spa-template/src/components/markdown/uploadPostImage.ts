import { photographyApi } from "../../services/all_api";
import { appendPhotograph } from "../../utils/avifThumbnail";
import type { UploadedImage } from "./formatting";

/** Uploads one image for a post and resolves to its stored address; rejects on failure. */
export type ImageUploader = (image: File) => Promise<UploadedImage>;

/**
 * Stores an image pasted, dropped, or chosen in the post editor as a
 * photograph in the post context, the same upload the photograph gallery uses
 * without a location. The file name doubles as the image's alternative text.
 */
export const uploadPostImage: ImageUploader = async (image) => {
  const fileName = image.name || "post-image";
  const formData = new FormData();
  // An AVIF is stored as uploaded and needs a thumbnail rendered here.
  await appendPhotograph(formData, "file", image, fileName);
  formData.append("context", "post");
  formData.append("comments", fileName);
  formData.append("lat", "0");
  formData.append("lon", "0");
  const response = await photographyApi.uploadPhotograph(formData);
  const link = response.success ? response.data.photograph_link : "";
  if (!link) throw new Error("The server stored no address for the uploaded image");
  return { url: link, alt: fileName };
};
