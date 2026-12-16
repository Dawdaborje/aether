<script lang="ts">
	import { titleCrumb } from '$lib/components/layout/pageTrail.svelte';
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { apiFetch } from '$lib/api/client';
	import { errorMessage, mfaNext, mfaStatus, post, type MfaStatus } from '$lib/auth/mfa';

	// An app with no browser shows a short code; the person types it here, checks which app and where it asks from,
	// and approves or refuses. Their second factor is asked for when the organization's policy wants it.
	let userCode = $state(page.url.searchParams.get('user_code') ?? '');
	let request = $state<{ name: string; platform: string; ip: string } | null>(null);
	let mfa = $state<MfaStatus | null>(null);
	let code = $state('');
	let working = $state(false);
	let failed = $state<string | null>(null);
	let outcome = $state<'approved' | 'refused' | null>(null);
	onMount(async () => (mfa = await mfaStatus()));

	async function look() {
		if (working || !userCode.trim()) return;
		working = true;
		failed = null;
		const response = await apiFetch(
			`/api/nexus/v1/auth/device/request?user_code=${encodeURIComponent(userCode.trim())}`
		);
		const body = await response.json().catch(() => ({}));
		working = false;
		if (response.ok) request = body;
		else failed = errorMessage(body, 'That code was not found.');
	}

	async function decide(approve: boolean) {
		if (working) return;
		working = true;
		failed = null;
		const answer = await post('/api/nexus/v1/auth/device/decision', {
			user_code: userCode.trim(),
			approve,
			mfa_code: code || undefined
		});
		working = false;
		if (answer.ok) {
			outcome = approve ? 'approved' : 'refused';
			return;
		}
		failed = errorMessage(answer.body, 'That did not work.');
		if (mfaNext(answer.body) === 'code') mfa = { ...(mfa as MfaStatus), needs: 'code' };
	}

	titleCrumb('Connect device');
</script>

<div class="mx-auto flex max-w-md flex-col gap-4 p-6">
	<h1 class="text-xl font-semibold">Connect an app with a code</h1>
	{#if outcome}
		<p>
			{outcome === 'approved'
				? 'Approved. The app signs in now.'
				: 'Refused. Nothing was connected.'}
		</p>
	{:else if !request}
		<label class="text-sm" for="device-code">The code the app shows</label>
		<Input
			id="device-code"
			bind:value={userCode}
			placeholder="XXXX-XXXX"
			autocapitalize="characters"
		/>
		{#if failed}<p role="alert" class="text-destructive">{failed}</p>{/if}
		<Button onclick={look} disabled={working || !userCode.trim()}>Continue</Button>
	{:else}
		<p>
			<strong>{request.name}</strong> ({request.platform}) asks to sign in to your account, from the
			address
			<strong>{request.ip || 'unknown'}</strong>.
		</p>
		<p class="text-sm text-muted-foreground">
			Approve only if you started this yourself, on a device you recognise.
		</p>
		{#if mfa?.needs === 'enroll'}
			<p role="alert">
				Your organization requires a second step. <a class="underline" href="/web/profile"
					>Set it up in your profile</a
				>, then come back.
			</p>
		{:else}
			{#if mfa?.needs === 'code'}
				<label class="text-sm" for="device-mfa"
					>Code from your authenticator app (or a recovery code)</label
				>
				<Input id="device-mfa" bind:value={code} autocomplete="one-time-code" />
			{/if}
			{#if failed}<p role="alert" class="text-destructive">{failed}</p>{/if}
			<div class="flex gap-2">
				<Button onclick={() => decide(true)} disabled={working || (mfa?.needs === 'code' && !code)}
					>Approve</Button
				>
				<Button variant="outline" onclick={() => decide(false)} disabled={working}>Refuse</Button>
			</div>
		{/if}
	{/if}
</div>
