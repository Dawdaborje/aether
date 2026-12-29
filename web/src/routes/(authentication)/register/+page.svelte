<script lang="ts">
	import { tabName } from '$lib/components/layout/pageTrail.svelte';
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { useQueryClient } from '@tanstack/svelte-query';
	import { fetchAuthMethods, fetchMe } from '$lib/auth/api';
	import { gotoLanding, gotoPluginPage, nextSlug } from '$lib/auth/landing';
	import { announceSessionChanged } from '$lib/auth/session.svelte';
	import { confirmSignUp, inviteCode, startSignUp, type SignUpRules } from '$lib/auth/signUp';
	import AuthFrame from '$lib/components/auth/AuthFrame.svelte';
	import ScreenView from '$lib/components/auth/ScreenView.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { themeStore } from '$lib/theme/themeStore.svelte';

	const screen = $derived(themeStore.theme.shell?.screens?.register ?? null);
	const client = useQueryClient();

	let step = $state<'checking' | 'closed' | 'form' | 'code' | 'waiting'>('checking');
	let rules = $state<SignUpRules | null>(null);
	let name = $state('');
	let email = $state('');
	let password = $state('');
	let invitation = $state('');
	let withInvitation = $state(false);
	let token = '';
	let code = $state('');
	let error = $state('');
	let working = $state(false);

	const slug = $derived(nextSlug(page.url.searchParams.get('next')));
	/** Someone with an account signs in and uses the invitation there; anyone else goes where they were going. */
	const loginHref = $derived.by(() => {
		const next = invitation.trim()
			? `/start#invite=${encodeURIComponent(invitation.trim())}`
			: slug === null
				? ''
				: `/${slug}`;
		return resolve('/login') + (next ? `?next=${encodeURIComponent(next)}` : '');
	});

	onMount(async () => {
		invitation = inviteCode(location.hash);
		withInvitation = invitation !== '';
		const me = await fetchMe().catch(() => null);
		if (me) {
			if (invitation) await gotoPluginPage(`start#invite=${encodeURIComponent(invitation)}`);
			else await gotoLanding(me.user, { replaceState: true });
			return;
		}
		rules = (await fetchAuthMethods()).sign_up ?? null;
		if (rules?.mode === 'invited') withInvitation = true;
		step = rules ? 'form' : 'closed';
	});

	async function attempt(work: () => Promise<void>) {
		if (working) return;
		working = true;
		error = '';
		try {
			await work();
		} catch (err) {
			error = err instanceof Error ? err.message : 'Something went wrong. Try again.';
		} finally {
			working = false;
		}
	}

	const create = (event: SubmitEvent) => {
		event.preventDefault();
		void attempt(async () => {
			const answer = await startSignUp({
				name,
				email,
				password,
				invitation: invitation.trim() || undefined
			});
			if (answer.next === 'sign_in') {
				// eslint-disable-next-line svelte/no-navigation-without-resolve
				await goto(loginHref);
				return;
			}
			token = answer.token ?? '';
			code = '';
			step = answer.next;
		});
	};

	const confirm = (event: SubmitEvent) => {
		event.preventDefault();
		void attempt(async () => {
			const answer = await confirmSignUp(token, code.trim());
			if (answer.next === 'waiting') {
				step = 'waiting';
				return;
			}
			password = '';
			// Anything read before was read as a visitor.
			await client.invalidateQueries();
			announceSessionChanged(true);
			if (answer.mfa) {
				const next = slug === null ? '' : `?next=${encodeURIComponent(`/${slug}`)}`;
				// eslint-disable-next-line svelte/no-navigation-without-resolve
				await goto(`${resolve('/login/verify')}${next}`, { replaceState: true });
				return;
			}
			const me = await fetchMe();
			if (slug !== null) await gotoPluginPage(slug, { replaceState: true });
			else if (me && !me.session.org_database_id) await goto(resolve('/start'), { replaceState: true });
			else await gotoLanding(me?.user, { replaceState: true });
		});
	};

	tabName(() => 'Create your account');
</script>

{#snippet problem()}
	{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
{/snippet}

{#snippet content()}
	{#if step === 'closed'}
		<div class="space-y-4">
			<h1 class="text-2xl font-semibold">Registration closed</h1>
			<p class="text-sm text-muted-foreground">
				An administrator creates the accounts here. Ask them for one.
			</p>
			<a class="text-sm underline" href={resolve('/login')}>Back to sign in</a>
		</div>
	{:else if step === 'waiting'}
		<div class="space-y-4" role="status">
			<h1 class="text-2xl font-semibold">Waiting for approval</h1>
			<p class="text-sm text-muted-foreground">
				An administrator looks at your request. You get an email when they have answered.
			</p>
			<a class="text-sm underline" href={resolve('/login')}>Back to sign in</a>
		</div>
	{:else if step === 'code'}
		<form class="space-y-5" onsubmit={confirm}>
			<div class="space-y-2">
				<h1 class="text-2xl font-semibold">Check your email</h1>
				<p class="text-sm text-muted-foreground">
					We sent a 6-digit code to <span class="text-foreground">{email.trim()}</span>. It works for 15
					minutes.
				</p>
			</div>
			<div class="space-y-2">
				<Label for="sign-up-code">Code</Label>
				<Input
					id="sign-up-code"
					bind:value={code}
					inputmode="numeric"
					autocomplete="one-time-code"
					maxlength={6}
					required
					aria-invalid={error ? true : undefined}
				/>
			</div>
			{@render problem()}
			<Button type="submit" size="lg" class="w-full" disabled={working || code.trim().length !== 6}>
				{working ? 'Checking…' : 'Continue'}
			</Button>
			<Button
				type="button"
				variant="ghost"
				class="w-full"
				onclick={() => {
					error = '';
					step = 'form';
				}}>Change my details or get a new code</Button
			>
		</form>
	{:else if step === 'form'}
		<form class="space-y-5" onsubmit={create}>
			<div class="space-y-2">
				<h1 data-part="auth.heading" class="text-2xl font-semibold">Create your account</h1>
				<p class="text-sm text-muted-foreground">
					{rules?.mode === 'invited'
						? 'You need an invitation to create an account here.'
						: rules?.mode === 'approval' && !withInvitation
							? 'An administrator approves new accounts.'
							: 'One account for everything here.'}
				</p>
			</div>
			<div class="space-y-2">
				<Label for="sign-up-name">Full name</Label>
				<Input id="sign-up-name" bind:value={name} autocomplete="name" maxlength={100} required />
			</div>
			<div class="space-y-2">
				<Label for="sign-up-email">Email</Label>
				<Input id="sign-up-email" type="email" bind:value={email} autocomplete="email" required />
			</div>
			<div class="space-y-2">
				<Label for="sign-up-password">Password</Label>
				<Input
					id="sign-up-password"
					type="password"
					bind:value={password}
					autocomplete="new-password"
					minlength={12}
					maxlength={128}
					required
					aria-describedby="sign-up-password-help"
				/>
				<p id="sign-up-password-help" class="text-xs text-muted-foreground">At least 12 characters</p>
			</div>
			{#if withInvitation}
				<div class="space-y-2">
					<Label for="sign-up-invitation">Invitation code</Label>
					<Input
						id="sign-up-invitation"
						bind:value={invitation}
						autocomplete="off"
						autocapitalize="characters"
						required={rules?.mode === 'invited'}
					/>
				</div>
			{:else if rules?.choices.includes('join')}
				<button type="button" class="text-sm underline" onclick={() => (withInvitation = true)}>
					I have an invitation code
				</button>
			{/if}
			{@render problem()}
			<Button type="submit" size="lg" class="w-full" disabled={working}>
				{working ? 'Creating…' : 'Create account'}
			</Button>
			<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
			<a class="block text-center text-sm underline" href={loginHref}>I already have an account</a>
		</form>
	{/if}
{/snippet}

{#if step === 'checking'}
	<div class="min-h-screen w-full bg-background" aria-busy="true"></div>
{:else if screen}
	<ScreenView def={screen} forms={{ 'registration-notice': content }} />
{:else}
	<AuthFrame>{@render content()}</AuthFrame>
{/if}
