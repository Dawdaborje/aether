<script lang="ts">
	import { titleCrumb } from '$lib/components/layout/pageTrail.svelte';
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { authSession } from '$lib/auth/session.svelte';
	import { gotoLanding } from '$lib/auth/landing';
	import { errorMessage, mfaNext, mfaStatus, post, type MfaStatus } from '$lib/auth/mfa';

	// The app opens this page in the system browser with a PKCE challenge, where to return, and a state to hand back.
	// The server checks the challenge and the return address itself; this page asks the person to say yes, and for
	// their second factor when the organization's policy wants it.
	const challenge = $derived(page.url.searchParams.get('code_challenge'));
	const returnTo = $derived(page.url.searchParams.get('redirect_uri'));
	const echo = $derived(page.url.searchParams.get('state'));
	const who = $derived(authSession.me?.user?.display_name || authSession.me?.user?.username || '');

	let mfa = $state<MfaStatus | null>(null);
	let code = $state('');
	let working = $state(false);
	let failed = $state<string | null>(null);
	let done = $state(false);
	onMount(async () => (mfa = await mfaStatus()));

	async function approve() {
		if (working || !challenge || !returnTo) return;
		working = true;
		failed = null;
		try {
			const answer = await post('/api/nexus/v1/auth/authorize', {
				code_challenge: challenge,
				redirect_uri: returnTo,
				state: echo,
				mfa_code: code || undefined
			});
			if (!answer.ok || typeof answer.body.redirect !== 'string') {
				failed = errorMessage(answer.body, 'The app could not be connected.');
				if (mfaNext(answer.body) === 'code') mfa = { ...(mfa as MfaStatus), needs: 'code' };
				return;
			}
			done = true;
			// The server only sends codes to the app's own return addresses (loopback or its claimed scheme).
			location.assign(answer.body.redirect);
		} catch {
			failed = 'The server could not be reached.';
		} finally {
			working = false;
		}
	}

	titleCrumb('Connect app');
</script>

<div class="mx-auto flex max-w-md flex-col gap-4 p-6">
	<h1 class="text-xl font-semibold">Connect the MyAether app</h1>
	{#if !challenge || !returnTo}
		<p>This link is incomplete. Start again from the app.</p>
	{:else if done}
		<p>Done. You can return to the app.</p>
	{:else}
		<p>
			The MyAether app on your device asks to sign in{who ? ` as ${who}` : ''}. It will see only
			what you can see here. You can remove the device later from your devices list.
		</p>
		<p class="text-sm text-muted-foreground">
			Only approve if you just started this from the app yourself.
		</p>
		{#if mfa?.needs === 'enroll'}
			<p role="alert">
				Your organization requires a second step. <a class="underline" href="/web/profile"
					>Set it up in your profile</a
				>, then come back.
			</p>
		{:else}
			{#if mfa?.needs === 'code'}
				<label class="text-sm" for="connect-code"
					>Code from your authenticator app (or a recovery code)</label
				>
				<Input id="connect-code" bind:value={code} autocomplete="one-time-code" />
			{/if}
			{#if failed}<p role="alert" class="text-destructive">{failed}</p>{/if}
			<div class="flex gap-2">
				<Button onclick={approve} disabled={working || (mfa?.needs === 'code' && !code)}
					>Connect the app</Button
				>
				<Button variant="outline" onclick={() => gotoLanding(authSession.me?.user)}>Cancel</Button>
			</div>
		{/if}
	{/if}
</div>
