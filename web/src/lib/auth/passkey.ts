import { post } from '$lib/auth/mfa';

/** Passkeys (WebAuthn). The server speaks base64url; the browser speaks bytes. */

export const toBase64Url = (bytes: ArrayBuffer | Uint8Array): string =>
	btoa(String.fromCharCode(...new Uint8Array(bytes)))
		.replace(/\+/g, '-')
		.replace(/\//g, '_')
		.replace(/=+$/, '');

export const fromBase64Url = (text: string): Uint8Array<ArrayBuffer> =>
	Uint8Array.from(atob(text.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0));

export const passkeysSupported = (): boolean =>
	typeof window !== 'undefined' && typeof window.PublicKeyCredential !== 'undefined';

type CreationOptions = {
	challenge: string;
	rp_name: string;
	user: { id: string; name: string; display_name: string };
	exclude: string[];
};

type Answer = Awaited<ReturnType<typeof post>>;

const known = (ids: string[]) =>
	ids.map((id) => ({ type: 'public-key' as const, id: fromBase64Url(id) }));

/** The browser's prompt was closed, timed out or refused: there is nothing to send. */
export const PASSKEY_CANCELLED = 'The passkey was not used. Try again.';

async function createCredential(options: CreationOptions) {
	const credential = (await navigator.credentials.create({
		publicKey: {
			challenge: fromBase64Url(options.challenge),
			rp: { name: options.rp_name },
			user: {
				id: fromBase64Url(options.user.id),
				name: options.user.name,
				displayName: options.user.display_name
			},
			// ES256, then RS256 (some Windows devices).
			pubKeyCredParams: [
				{ type: 'public-key', alg: -7 },
				{ type: 'public-key', alg: -257 }
			],
			excludeCredentials: known(options.exclude),
			// Stored on the device, so it can sign in with no user name typed.
			authenticatorSelection: { residentKey: 'preferred', userVerification: 'preferred' },
			attestation: 'none'
		}
	})) as PublicKeyCredential;
	const response = credential.response as AuthenticatorAttestationResponse;
	const key = response.getPublicKey();
	if (!key) throw new Error('This kind of passkey is not supported.');
	return {
		client_data_json: toBase64Url(response.clientDataJSON),
		authenticator_data: toBase64Url(response.getAuthenticatorData()),
		public_key: toBase64Url(key),
		alg: response.getPublicKeyAlgorithm()
	};
}

async function getAssertion(
	challenge: string,
	allow: string[],
	userVerification: UserVerificationRequirement
) {
	const credential = (await navigator.credentials.get({
		publicKey: {
			challenge: fromBase64Url(challenge),
			allowCredentials: known(allow),
			userVerification
		}
	})) as PublicKeyCredential;
	const response = credential.response as AuthenticatorAssertionResponse;
	return {
		credential_id: toBase64Url(credential.rawId),
		client_data_json: toBase64Url(response.clientDataJSON),
		authenticator_data: toBase64Url(response.authenticatorData),
		signature: toBase64Url(response.signature)
	};
}

/**
 * Ask for a challenge at `optionsPath`, have a passkey answer it, send the answer to `answerPath`. A refused request is
 * returned as it is, for the caller to show; `null` when the person closed the browser's prompt.
 */
export async function usePasskey(
	optionsPath: string,
	answerPath: string,
	extra: Record<string, unknown> = {},
	userVerification: UserVerificationRequirement = 'preferred'
): Promise<Answer | null> {
	const options = await post(optionsPath, {});
	if (!options.ok) return options;
	let assertion;
	try {
		assertion = await getAssertion(
			options.body.challenge,
			options.body.allow ?? [],
			userVerification
		);
	} catch {
		return null;
	}
	return post(answerPath, { ...assertion, ...extra });
}

/** Make a passkey on this device and keep it; `null` when the person closed the browser's prompt. */
export async function addPasskey(label: string): Promise<Answer | null> {
	const options = await post('/api/auth/mfa/passkeys/options', {});
	if (!options.ok) return options;
	let registration;
	try {
		registration = await createCredential(options.body as CreationOptions);
	} catch {
		return null;
	}
	return post('/api/auth/mfa/passkeys', { label, ...registration });
}
