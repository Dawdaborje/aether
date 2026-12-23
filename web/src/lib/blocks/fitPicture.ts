/**
 * A picture made small enough to keep with a page: at most `side` pixels a side and `bytes` bytes, as base64 without
 * the `data:` part. Drawing it again also drops what a file may carry besides the picture (place, camera, script).
 * Rejects when the file is not a picture.
 */
export async function fitPicture(file: File, side: number, bytes: number): Promise<string> {
	// An SVG is vector, so keep it whole as base64 rather than rasterise it through a canvas; its size is checked when it is kept.
	if (file.type === 'image/svg+xml') {
		const data = await new Promise<string>((resolve, reject) => {
			const reader = new FileReader();
			reader.onload = () => resolve(String(reader.result));
			reader.onerror = () => reject(reader.error ?? new Error('could not read the picture'));
			reader.readAsDataURL(file);
		});
		return data.slice(data.indexOf(',') + 1);
	}
	const url = URL.createObjectURL(file);
	try {
		const image = new Image();
		image.src = url;
		await image.decode();
		const [w, h] = [image.naturalWidth || side, image.naturalHeight || side];
		for (let scale = Math.min(1, side / Math.max(w, h)); ; scale *= 0.75) {
			const canvas = document.createElement('canvas');
			canvas.width = Math.max(1, Math.round(w * scale));
			canvas.height = Math.max(1, Math.round(h * scale));
			canvas.getContext('2d')!.drawImage(image, 0, 0, canvas.width, canvas.height);
			// Safari cannot write WebP and answers PNG instead; JPEG is far smaller for a large photo.
			let data = canvas.toDataURL('image/webp', 0.82);
			if (!data.startsWith('data:image/webp') && side > 512)
				data = canvas.toDataURL('image/jpeg', 0.82);
			const base64 = data.slice(data.indexOf(',') + 1);
			if (base64.length * 0.75 <= bytes) return base64;
		}
	} finally {
		URL.revokeObjectURL(url);
	}
}
