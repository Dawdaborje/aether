<script lang="ts">
	import { tabName } from '$lib/components/layout/pageTrail.svelte';
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { useQueryClient } from '@tanstack/svelte-query';
	import { Button } from '$lib/components/ui/button';
	import { Checkbox } from '$lib/components/ui/checkbox';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import MfaSetupSteps from '$lib/auth/MfaSetupSteps.svelte';
	import { fetchMe } from '$lib/auth/api';
	import {
		challengeState,
		confirmChallenge,
		enrollChallenge,
		refusal,
		skipChallenge,
		verifyChallenge,
		type ChallengeState
	} from '$lib/auth/challenge';
	import { gotoLanding, gotoPluginPage, nextSlug } from '$lib/auth/landing';
	import { announceSessionChanged } from '$lib/auth/session.svelte';
	import { PASSKEY_CANCELLED, passkeysSupported, usePasskey } from '$lib/auth/passkey';

	const EXPIRED = 'Your sign-in expired, sign in again.';
	const client = useQueryClient();

	let challenge = $state<ChallengeState | null>(null);
	let code = $state('');
	let recoveryMode = $state(false);
	let remember = $state(false);
	let setup = $state<{ secret: string; uri: string } | null>(null);
	let recovery = $state<string[] | null>(null);
	/** The challenge ended while the recovery codes were being shown: they lead back to the login page. */
	let expired = $state(false);
	let failed = $state('');
	let working = $state(false);

	/** The page asked for after sign-in, when it is a path inside this app (see nextSlug). */
	function nextPath(): string | null {
		const slug = nextSlug(page.url.searchParams.get('next'));
		return slug === null ? null : `/${slug}`;
	}

	function signInAgain(reason: '1' | 'attempts' = '1'): Promise<void> {
		const next = nextPath();
		const url = `${resolve('/login')}?expired=${reason}${next ? `&next=${encodeURIComponent(next)}` : ''}`;
		// The path comes from resolve(); only a fixed query string and the validated next are appended.
		// eslint-disable-next-line svelte/no-navigation-without-resolve
		return goto(url, { replaceState: true });
	}

	onMount(async () => {
		challenge = await challengeState().catch(() => null);
		if (!challenge) await signInAgain();
	});

	/** Signed in: on to the page they asked for, else their landing area. */
	async function finish() {
		if (expired) return signInAgain();
		// Anything read before signing in was read as a visitor; other tabs share the new cookie.
		await client.invalidateQueries();
		announceSessionChanged();
		const slug = nextSlug(page.url.searchParams.get('next'));
		if (slug !== null) return gotoPluginPage(slug, { replaceState: true });
		const me = await fetchMe().catch(() => null);
		await gotoLanding(me?.user, { replaceState: true });
	}

	type Answer = Awaited<ReturnType<typeof verifyChallenge>>;

	/** Send a step; a refused answer becomes the message, an ended challenge goes back to sign-in. */
	async function step(send: () => Promise<Answer>, done: (body: Answer['body']) => unknown) {
		if (working) return;
		working = true;
		failed = '';
		const answer = await send().catch(() => null);
		working = false;
		if (!answer) {
			failed = 'The server could not be reached. Try again.';
			return;
		}
		if (answer.ok) {
			code = '';
			await done(answer.body);
			return;
		}
		const refused = refusal(answer.status, answer.body);
		if (refused.kind === 'sign-in') await signInAgain(refused.expired);
		else if (refused.kind === 'message') failed = refused.text;
		else {
			setup = null;
			recovery = refused.codes;
			expired = true;
			failed = EXPIRED;
		}
	}

	/** Without an authenticator app the only code is a recovery code. */
	const askRecovery = $derived(recoveryMode || challenge?.app === false);

	async function passkey() {
		if (working) return;
		working = true;
		failed = '';
		const answer = await usePasskey(
			'/api/auth/mfa/challenge/passkey/options',
			'/api/auth/mfa/challenge/passkey/verify',
			remember ? { remember } : {}
		).catch(() => undefined);
		working = false;
		if (answer === null) failed = PASSKEY_CANCELLED;
		else if (answer === undefined) failed = 'The server could not be reached. Try again.';
		else if (answer.ok) await finish();
		else {
			const refused = refusal(answer.status, answer.body);
			if (refused.kind === 'sign-in') await signInAgain(refused.expired);
			else if (refused.kind === 'message') failed = refused.text;
		}
	}

	/** The code box takes focus when it appears, on open and after switching to a recovery code. */
	const focus = (node: HTMLElement) => node.focus();

	function submitCode(event: Event) {
		event.preventDefault();
		void step(() => verifyChallenge(code.trim(), remember), finish);
	}
	const start = () =>
		step(
			() => enrollChallenge(),
			(body) => (setup = body)
		);
	const skip = () => step(() => skipChallenge(), finish);
	const confirm = () =>
		step(
			() => confirmChallenge(code.trim()),
			(body) => {
				setup = null;
				recovery = body.recovery_codes;
			}
		);

	tabName(() => 'Two-step sign-in');
</script>

<div class="mx-auto flex min-h-[70vh] w-full max-w-md flex-col justify-center px-4 py-10">
	<h1 class="text-2xl font-semibold tracking-tight">Two-step sign-in</h1>
	{#if !challenge}
		<p class="mt-2 text-sm text-muted-foreground" aria-busy="true">Checking your sign-in…</p>
	{:else if challenge.need === 'code'}
		<form class="mt-6 space-y-4" onsubmit={submitCode}>
			{#if challenge.passkey && passkeysSupported()}
				<Button type="button" class="w-full" onclick={passkey} disabled={working}>
					Use your passkey
				</Button>
			{/if}
			{#if askRecovery}
				<div class="space-y-2">
					<Label for="mfa-code">Recovery code</Label>
					<Input
						id="mfa-code"
						autocomplete="off"
						spellcheck="false"
						aria-invalid={failed ? true : undefined}
						aria-describedby="mfa-error"
						{@attach focus}
						bind:value={code}
						required
					/>
				</div>
			{:else}
				<div class="space-y-2">
					<Label for="mfa-code">Six-digit code from your authenticator app</Label>
					<Input
						id="mfa-code"
						inputmode="numeric"
						autocomplete="one-time-code"
						maxlength={6}
						placeholder="123456"
						aria-invalid={failed ? true : undefined}
						aria-describedby="mfa-error"
						{@attach focus}
						bind:value={code}
						required
					/>
				</div>
			{/if}
			{#if challenge.remember_days}
				<div class="flex items-center gap-2">
					<Checkbox id="mfa-remember" bind:checked={remember} />
					<Label for="mfa-remember">
						Don't ask on this browser for {challenge.remember_days}
						{challenge.remember_days === 1 ? 'day' : 'days'}
					</Label>
				</div>
			{/if}
			<Button type="submit" class="w-full" disabled={working || !code.trim()}>Continue</Button>
			{#if challenge.app !== false}
				<button
					type="button"
					class="text-sm underline"
					onclick={() => {
						recoveryMode = !recoveryMode;
						code = '';
					}}
				>
					{recoveryMode ? 'Use a code from the app' : 'Use a recovery code'}
				</button>
			{/if}
		</form>
	{:else}
		<div class="mt-6 space-y-3">
			{#if !setup && !recovery}
				<p class="text-sm text-muted-foreground">
					Your organization requires a second step to sign in. Set up an authenticator app to
					continue.
				</p>
				<Button onclick={start} disabled={working}>Set up</Button>
				{#if challenge.grace_days_left}
					<Button variant="ghost" onclick={skip} disabled={working}>
						Set up later ({challenge.grace_days_left}
						{challenge.grace_days_left === 1 ? 'day' : 'days'} left)
					</Button>
				{/if}
			{:else}
				<MfaSetupSteps
					{setup}
					{recovery}
					bind:code
					{working}
					errorId={failed ? 'mfa-error' : undefined}
					confirmLabel="Turn on and sign in"
					onconfirm={confirm}
					onsaved={finish}
				/>
			{/if}
		</div>
	{/if}
	<p id="mfa-error" class="mt-4 text-sm text-destructive" role="alert" aria-live="assertive">
		{failed}
	</p>
</div>
