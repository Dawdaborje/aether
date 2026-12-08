<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { useQueryClient } from '@tanstack/svelte-query';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import MfaSetupSteps from '$lib/auth/MfaSetupSteps.svelte';
	import { fetchMe } from '$lib/auth/api';
	import {
		challengeState,
		confirmChallenge,
		enrollChallenge,
		verifyChallenge,
		type ChallengeState
	} from '$lib/auth/challenge';
	import { errorMessage } from '$lib/auth/mfa';
	import { gotoLanding, gotoPluginPage, nextSlug } from '$lib/auth/landing';
	import { announceSessionChanged } from '$lib/auth/session.svelte';

	const EXPIRED = 'Your sign-in expired, sign in again.';
	const client = useQueryClient();

	let challenge = $state<ChallengeState | null>(null);
	let code = $state('');
	let recoveryMode = $state(false);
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

	function signInAgain(): Promise<void> {
		const next = nextPath();
		const url = `${resolve('/login')}?expired=1${next ? `&next=${encodeURIComponent(next)}` : ''}`;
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
		if (answer.status === 401) {
			// The factor was set up but the challenge was lost: its recovery codes are shown nowhere else.
			if (Array.isArray(answer.body?.recovery_codes)) {
				setup = null;
				recovery = answer.body.recovery_codes;
				expired = true;
				failed = EXPIRED;
				return;
			}
			await signInAgain();
			return;
		}
		const left = answer.body?.attempts_left;
		failed =
			errorMessage(answer.body, 'That did not work.') +
			(typeof left === 'number' ? ` (${left} ${left === 1 ? 'try' : 'tries'} left)` : '');
	}

	function submitCode(event: Event) {
		event.preventDefault();
		void step(() => verifyChallenge(code.trim()), finish);
	}
	const start = () =>
		step(
			() => enrollChallenge(),
			(body) => (setup = body)
		);
	const confirm = () =>
		step(
			() => confirmChallenge(code.trim()),
			(body) => {
				setup = null;
				recovery = body.recovery_codes;
			}
		);
</script>

<div class="mx-auto flex min-h-[70vh] w-full max-w-md flex-col justify-center px-4 py-10">
	<h1 class="text-2xl font-semibold tracking-tight">Two-step sign-in</h1>
	{#if !challenge}
		<p class="mt-2 text-sm text-muted-foreground" aria-busy="true">Checking your sign-in…</p>
	{:else if challenge.need === 'code'}
		<form class="mt-6 space-y-4" onsubmit={submitCode}>
			{#if recoveryMode}
				<div class="space-y-2">
					<Label for="mfa-code">Recovery code</Label>
					<Input id="mfa-code" autocomplete="off" spellcheck="false" bind:value={code} required />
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
						bind:value={code}
						required
					/>
				</div>
			{/if}
			<Button type="submit" class="w-full" disabled={working || !code.trim()}>Continue</Button>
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
		</form>
	{:else}
		<div class="mt-6 space-y-3">
			{#if !setup && !recovery}
				<p class="text-sm text-muted-foreground">
					Your organization requires a second step to sign in. Set up an authenticator app to
					continue.
				</p>
				<Button onclick={start} disabled={working}>Set up</Button>
			{:else}
				<MfaSetupSteps
					{setup}
					{recovery}
					bind:code
					{working}
					confirmLabel="Turn on and sign in"
					onconfirm={confirm}
					onsaved={finish}
				/>
			{/if}
		</div>
	{/if}
	<p class="mt-4 text-sm text-destructive" role="alert" aria-live="assertive">{failed}</p>
</div>
