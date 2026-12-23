import { describe, expect, it } from 'vite-plus/test';
import {
	formatValue,
	fragmentValues,
	hrefOf,
	inkOn,
	isLocalAddress,
	pictureUrl,
	themeStyle
} from './safe';

describe('links of a block', () => {
	it('opens the places a block may name', () => {
		expect(hrefOf({ kind: 'web', value: 'https://example.com/a?b=1' }, {})).toBe(
			'https://example.com/a?b=1'
		);
		expect(hrefOf({ kind: 'phone', value: '+220 700' }, {})).toBeNull();
		expect(hrefOf({ kind: 'phone', value: '+2207000000' }, {})).toBe('tel:+2207000000');
		expect(hrefOf({ kind: 'whatsapp', value: '+2207000000' }, {})).toBe('https://wa.me/2207000000');
		expect(hrefOf({ kind: 'route', value: '/portal/buy?a=1' }, {})).toMatch(/\/portal\/buy\?a=1$/);
		expect(hrefOf({ kind: 'local', from: 'out' }, { out: 'http://10.5.50.1/logout' })).toBe(
			'http://10.5.50.1/logout'
		);
	});

	it('draws no link for anything else', () => {
		for (const link of [
			{ kind: 'web', value: 'javascript:alert(1)' },
			{ kind: 'web', value: 'http://example.com' },
			{ kind: 'web', value: 'https://good.example@evil.example/' },
			{ kind: 'route', value: '//evil.example' },
			{ kind: 'route', value: '/\\evil.example' },
			{ kind: 'route', value: 'javascript:alert(1)' },
			{ kind: 'local', value: 'https://evil.example/login' },
			{ kind: 'local', value: 'javascript:alert(1)//10.0.0.1' },
			{ kind: 'local', from: 'missing' },
			{ kind: 'other', value: 'https://example.com' },
			'https://example.com',
			null
		])
			expect(hrefOf(link, {}), JSON.stringify(link)).toBeNull();
	});

	it('knows an address on the local network', () => {
		for (const ok of [
			'http://192.168.88.1/login',
			'http://10.1.2.3:80/x',
			'http://172.20.0.1/',
			'http://hotspot.lan/a'
		])
			expect(isLocalAddress(ok), ok).toBe(true);
		for (const bad of [
			'http://8.8.8.8/',
			'http://172.32.0.1/',
			'http://a@10.0.0.1/',
			'ftp://10.0.0.1/',
			'http://lan.evil.example/',
			'http://10.0.0.1.evil.example/',
			''
		])
			expect(isLocalAddress(bad), bad).toBe(false);
	});
});

describe('the look', () => {
	it('uses only checked values', () => {
		const css = themeStyle({
			accent: '#0369a1',
			text: 'red;background:url(https://evil.example)',
			font: 'x;}',
			radius: 9999,
			background: { kind: 'color', color: 'url(x)' }
		});
		expect(css).toContain('--b-accent:#0369a1');
		expect(css).not.toMatch(/url|evil|x;}|9999/);
	});

	it('picks writing that can be read on a colour', () => {
		expect(inkOn('#ffffff')).toBe('#111827');
		expect(inkOn('#0c4a6e')).toBe('#ffffff');
	});

	it('shows only real picture types', () => {
		expect(pictureUrl({ type: 'image/png', data: 'iVBORw0KGgo=' })).toBe(
			'data:image/png;base64,iVBORw0KGgo='
		);
		expect(pictureUrl({ type: 'image/svg+xml', data: 'AAAA' })).toBe('data:image/svg+xml;base64,AAAA');
		expect(pictureUrl({ type: 'image/gif', data: 'AAAA' })).toBeNull();
		expect(pictureUrl({ type: 'image/png', data: '"onerror=' })).toBeNull();
	});
});

describe('values', () => {
	it('takes only the named ones from the fragment', () => {
		expect(fragmentValues('#time=90&code=AB%2BC&other=1&code=2', ['time', 'code'])).toEqual({
			time: '90',
			code: 'AB+C'
		});
	});

	it('writes them for people', () => {
		expect(formatValue('3700', 'duration')).toBe('1 h 1 min');
		expect(formatValue('59', 'duration')).toBe('59 s');
		expect(formatValue('180000', 'duration')).toBe('2 d 2 h');
		expect(formatValue('1500000', 'bytes')).toBe('1.5 MB');
		expect(formatValue('2000', 'bytes')).toBe('2 KB');
		expect(formatValue('', 'bytes')).toBe('');
		expect(formatValue('abc', 'duration')).toBe('');
		expect(formatValue('ABCD', undefined)).toBe('ABCD');
	});
});
