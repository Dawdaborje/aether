const MAX_SIDE = 256;

/**
 * A picture as a small PNG data URL, so it can be kept in a setting and shown before sign-in
 * (uploaded files need a session). Rejects when the file is not a picture.
 */
export async function shrinkToDataUrl(file: File): Promise<string> {
	const url = URL.createObjectURL(file);
	try {
		const image = new Image();
		image.src = url;
		await image.decode();
		// An SVG without a size of its own reports 0.
		const width = image.naturalWidth || MAX_SIDE;
		const height = image.naturalHeight || MAX_SIDE;
		const scale = Math.min(1, MAX_SIDE / Math.max(width, height));
		const canvas = document.createElement('canvas');
		canvas.width = Math.max(1, Math.round(width * scale));
		canvas.height = Math.max(1, Math.round(height * scale));
		canvas.getContext('2d')!.drawImage(image, 0, 0, canvas.width, canvas.height);
		return canvas.toDataURL('image/png');
	} finally {
		URL.revokeObjectURL(url);
	}
}
