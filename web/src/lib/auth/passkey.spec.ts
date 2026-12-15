import { describe, expect, it } from 'vitest';
import { fromBase64Url, toBase64Url } from './passkey';

describe('base64url', () => {
	it('round trips bytes without padding or url-unsafe characters', () => {
		const bytes = new Uint8Array([0, 251, 255, 190, 1]);
		const text = toBase64Url(bytes);
		expect(text).toBe('APv_vgE');
		expect(Array.from(fromBase64Url(text))).toEqual(Array.from(bytes));
	});
});
