import { describe, expect, it } from 'vite-plus/test';
import { inviteCode } from './signUp';

describe('inviteCode', () => {
	it('reads the code from the link and nothing else', () => {
		expect(inviteCode('#invite=ABCD-2345')).toBe('ABCD-2345');
		expect(inviteCode('#other=1&invite=%20x%20')).toBe('x');
		expect(inviteCode('')).toBe('');
		expect(inviteCode('#section')).toBe('');
	});
});
