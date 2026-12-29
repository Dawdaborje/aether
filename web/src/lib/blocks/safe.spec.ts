import { describe, expect, it, vi } from 'vite-plus/test';
import {
	deviceType,
	formatValue,
	fragmentValues,
	hrefOf,
	inkOn,
	isLocalAddress,
	pictureUrl,
	remember,
	remembered,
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

	it("knows the site's own router by its name, and no other", () => {
		const own = 'http://acme-wifi.example.com/login?username=A';
		expect(isLocalAddress(own, 'acme.example.com')).toBe(true);
		expect(isLocalAddress(own.replace('http:', 'https:'), 'acme.example.com')).toBe(true);
		expect(isLocalAddress(own, 'other.example.com')).toBe(false);
		expect(isLocalAddress(own, 'acme.example')).toBe(false);
		for (const bad of [
			'https://other-wifi.example.com/',
			'https://acme-wifi.example.com:8443/',
			'http://acme-wifi.example.com:8080/',
			'http://acme-wifi.example.com.evil.example/',
			'http://x@acme-wifi.example.com/'
		])
			expect(isLocalAddress(bad, 'acme.example.com'), bad).toBe(false);
	});

	it('remembers a value in this browser', () => {
		vi.stubGlobal('location', { protocol: 'https:' });
		vi.stubGlobal('document', { cookie: '' });
		remember({ code: 'ABCD-2345; Path=/x', 'Bad name': 'x', long: 'x'.repeat(201) });
		expect(remembered('code')).toBe('ABCD-2345; Path=/x');
		expect(remembered('long')).toBeUndefined();
		expect(remembered(undefined)).toBeUndefined();
		expect(document.cookie).toContain('Max-Age=86400');
		expect(document.cookie).toContain('Secure');
		remember({ code: '' });
		expect(document.cookie).toContain('Max-Age=0');
		vi.unstubAllGlobals();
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
		expect(pictureUrl({ type: 'image/svg+xml', data: 'AAAA' })).toBe(
			'data:image/svg+xml;base64,AAAA'
		);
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

	it('names the kind of device, for a phone that keeps its name to itself', () => {
		const mac = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15';
		expect(deviceType('Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) Mobile/15E148')).toBe(
			'iPhone'
		);
		expect(deviceType(mac, 5)).toBe('iPad');
		expect(deviceType(mac, 0)).toBe('Mac');
		expect(deviceType('Mozilla/5.0 (Linux; Android 10; K) Chrome/140 Mobile Safari')).toBe(
			'Android phone'
		);
		expect(deviceType('Mozilla/5.0 (Linux; Android 13) Chrome/140 Safari')).toBe('Android tablet');
		expect(deviceType('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')).toBe('Windows PC');
		expect(deviceType('curl/8')).toBeUndefined();
	});

	it('writes them for people', () => {
		expect(formatValue('3700', 'duration')).toBe('1 h 1 min');
		expect(formatValue('59', 'duration')).toBe('59 s');
		expect(formatValue('180000', 'duration')).toBe('2 d 2 h');
		expect(formatValue('1500000', 'bytes')).toBe('1.5 MB');
		expect(formatValue('2000', 'bytes')).toBe('2 KB');
		expect(formatValue('', 'bytes')).toBe('');
		expect(formatValue('120000000', 'bytes', '5000000000')).toBe('120 MB of 5 GB');
		expect(formatValue('0', 'bytes', '5000000000')).toBe('0 KB of 5 GB');
		expect(formatValue('2000', 'bytes', '0')).toBe('2 KB');
		expect(formatValue('', 'bytes', '5000')).toBe('');
		expect(formatValue('abc', 'duration')).toBe('');
		expect(formatValue('ABCD', undefined)).toBe('ABCD');
	});
});
