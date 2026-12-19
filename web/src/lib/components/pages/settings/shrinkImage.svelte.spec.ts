import { describe, expect, it } from 'vite-plus/test';
import { shrinkToDataUrl } from './shrinkImage';

describe('shrinkToDataUrl', () => {
	it('turns a big picture into a small PNG data URL', async () => {
		const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="512"/>';
		const url = await shrinkToDataUrl(new File([svg], 'a.svg', { type: 'image/svg+xml' }));
		expect(url.startsWith('data:image/png;base64,')).toBe(true);
		const image = new Image();
		image.src = url;
		await image.decode();
		expect([image.naturalWidth, image.naturalHeight]).toEqual([256, 128]);
	});

	it('refuses a file that is not a picture', async () => {
		await expect(shrinkToDataUrl(new File(['no'], 'a.txt'))).rejects.toThrow();
	});
});
