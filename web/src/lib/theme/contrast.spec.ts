import { describe, expect, it } from 'vite-plus/test';
import { contrastRatio, luminance, toHex } from './contrast';

describe('contrast', () => {
	it('black on white is 21:1 and a colour on itself 1:1', () => {
		expect(contrastRatio([0, 0, 0], [255, 255, 255])).toBeCloseTo(21, 5);
		expect(contrastRatio([51, 102, 153], [51, 102, 153])).toBeCloseTo(1, 5);
	});

	it('is the same whichever colour comes first', () => {
		expect(contrastRatio([255, 255, 255], [118, 118, 118])).toBeCloseTo(
			contrastRatio([118, 118, 118], [255, 255, 255]),
			10
		);
	});

	it('matches the WCAG figure for #767676 on white (just AA)', () => {
		expect(contrastRatio([118, 118, 118], [255, 255, 255])).toBeCloseTo(4.54, 2);
	});

	it('computes luminance and hex', () => {
		expect(luminance([255, 255, 255])).toBeCloseTo(1, 10);
		expect(toHex([1, 171, 255])).toBe('#01abff');
	});
});
