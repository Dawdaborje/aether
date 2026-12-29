<script lang="ts">
	import { tabName } from '$lib/components/layout/pageTrail.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { goto } from '$app/navigation';
	import { fetchSetupStatus } from '$lib/setup/api';
	import { onMount } from 'svelte';
	import { createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { gotoLanding, gotoPluginPage, nextSlug } from '$lib/auth/landing';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import CsrfErrorModal from '$lib/components/errors/CsrfErrorModal.svelte';
	import {
		fetchAuthMethods,
		fetchMe,
		CsrfError,
		loginLocal,
		oauthStartUrl,
		ServerUnavailableError,
		type AuthMethods,
		type MfaNeeded
	} from '$lib/auth/api';
	import { announceSessionChanged } from '$lib/auth/session.svelte';
	import { errorMessage } from '$lib/auth/mfa';
	import { PASSKEY_CANCELLED, passkeysSupported, usePasskey } from '$lib/auth/passkey';
	import { brandingStore } from '$lib/branding/brandingStore.svelte';

	import ScreenView from '$lib/components/auth/ScreenView.svelte';
	import { themeStore } from '$lib/theme/themeStore.svelte';

	/** The sign-in screen the active theme ships, if any. */
	const screen = $derived(themeStore.theme.shell?.screens?.login ?? null);
	const client = useQueryClient();
	const login = createMutation(() => ({
		mutationFn: (input: { username: string; password: string }) =>
			loginLocal(input.username, input.password),
		// Anything read before signing in was read as a visitor.
		onSuccess: () => client.invalidateQueries()
	}));
	let methods = $state<AuthMethods | null>(null);
	let username = $state('');
	let password = $state('');
	let error = $state('');
	let loading = $state(false);
	/** Until we know nobody is signed in, the form is not drawn: someone who is would see it flash. */
	let checking = $state(true);
	let showPassword = $state(false);
	let csrf = $state<CsrfError['reason'] | null>(null);

	/** After login: the page they were trying to open, else the landing area for their role. */
	async function afterLogin(user: { is_super_user: boolean } | MfaNeeded) {
		const slug = nextSlug(page.url.searchParams.get('next'));
		if ('mfa' in user) {
			// Only a validated in-app path travels on to the second-factor page.
			const next = slug === null ? '' : `?next=${encodeURIComponent(`/${slug}`)}`;
			// eslint-disable-next-line svelte/no-navigation-without-resolve
			await goto(`${resolve('/login/verify')}${next}`, { replaceState: true });
			return;
		}
		if (slug !== null) {
			await gotoPluginPage(slug, { replaceState: true });
			return;
		}
		await gotoLanding(user, { replaceState: true });
	}

	onMount(async () => {
		// The second-factor page sends people back here when their sign-in ran out.
		const expired = page.url.searchParams.get('expired');
		if (expired !== null)
			error =
				expired === 'attempts'
					? 'Too many wrong codes. Sign in again.'
					: 'Your sign-in expired, sign in again.';
		// The server sends a refused single sign-on back here.
		const sso = page.url.searchParams.get('sso');
		if (sso !== null)
			error =
				{
					no_role: 'Your account at the provider has no access here. Ask an administrator.',
					other_account:
						'An account already uses your email address. Sign in to it the way you did before.',
					removed: 'Your access here was removed. Ask an administrator.'
				}[sso] ?? 'Single sign-on failed. Try again or ask an administrator.';
		// A fresh installation has nobody to sign in: it is set up first.
		if ((await fetchSetupStatus())?.needs_setup) {
			await goto(resolve('/setup'), { replaceState: true });
			return;
		}
		// An outage is not "logged out": keep the form so sign-in can report its own error.
		try {
			const me = await client.fetchQuery({
				queryKey: ['auth', 'me'],
				queryFn: fetchMe,
				staleTime: 0,
				retry: false
			});
			if (me) {
				await afterLogin(me.user);
				return;
			}
		} catch (err) {
			if (!(err instanceof ServerUnavailableError)) throw err;
		}
		try {
			methods = await client.fetchQuery({
				queryKey: ['auth', 'methods'],
				queryFn: fetchAuthMethods,
				retry: false
			});
		} finally {
			checking = false;
		}
	});

	async function onSubmit(e: Event) {
		e.preventDefault();
		error = '';
		loading = true;
		try {
			const user = await login.mutateAsync({ username, password });
			// Other tabs share this cookie; make them drop stale in-memory identity.
			announceSessionChanged();
			await afterLogin(user);
		} catch (err) {
			if (err instanceof CsrfError) csrf = err.reason;
			else error = err instanceof Error ? err.message : 'Login failed';
		} finally {
			loading = false;
		}
	}

	/** A passkey says who you are and checks it: no user name, password or code. */
	async function onPasskey() {
		error = '';
		loading = true;
		const answer = await usePasskey(
			'/api/auth/passkey/options',
			'/api/auth/passkey/sign-in',
			{},
			'required'
		).catch(() => undefined);
		if (answer?.ok) {
			await client.invalidateQueries();
			announceSessionChanged();
			const me = await fetchMe().catch(() => null);
			if (me) await afterLogin(me.user);
		} else if (answer === null) error = PASSKEY_CANCELLED;
		else error = errorMessage(answer?.body, 'The server could not be reached. Try again.');
		loading = false;
	}

	const localEnabled = $derived(methods?.enabled_methods?.includes('local') ?? true);
	const googleEnabled = $derived(methods?.enabled_methods?.includes('google') ?? false);
	const ssoEnabled = $derived(methods?.enabled_methods?.includes('oidc') ?? false);
	/** A theme's screen may have its own link to it. */
	const canRegister = $derived(
		Boolean(methods?.sign_up) && !JSON.stringify(screen ?? '').includes('"/register"')
	);
	const registerHref = $derived.by(() => {
		const slug = nextSlug(page.url.searchParams.get('next'));
		return resolve('/register') + (slug === null ? '' : `?next=${encodeURIComponent(`/${slug}`)}`);
	});

	tabName(() => 'Sign in');
</script>

<CsrfErrorModal bind:reason={csrf} />

<!-- Light / dark switch; the choice is kept in this browser and applies after sign-in too. -->
<button
	type="button"
	onclick={() => themeStore.setUserMode(themeStore.isDark ? 'light' : 'dark')}
	aria-label={themeStore.isDark ? 'Use light mode' : 'Use dark mode'}
	title={themeStore.isDark ? 'Light mode' : 'Dark mode'}
	class="fixed top-4 right-4 z-50 flex size-9 items-center justify-center rounded-md border border-border bg-background text-muted-foreground shadow-sm transition outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
>
	<AppIcon name={themeStore.isDark ? 'sun' : 'moon'} class="size-4" />
</button>

{#snippet loginForm()}
	{#if localEnabled}
		<form class="space-y-5" onsubmit={onSubmit}>
			<div class="space-y-2">
				<Label for="username" class="text-xs text-muted-foreground">Username or email</Label>
				<Input
					id="username"
					autocomplete="username"
					placeholder="you@example.com"
					aria-invalid={error ? true : undefined}
					bind:value={username}
					required
				/>
			</div>
			<div class="space-y-2">
				<Label for="password" class="text-xs text-muted-foreground">Password</Label>
				<div class="relative">
					<Input
						id="password"
						type={showPassword ? 'text' : 'password'}
						autocomplete="current-password"
						class="pr-12"
						aria-invalid={error ? true : undefined}
						bind:value={password}
						required
					/>
					<button
						type="button"
						class="absolute inset-y-0 right-0 grid w-10 place-items-center text-muted-foreground hover:text-foreground focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
						aria-label={showPassword ? 'Hide password' : 'Show password'}
						aria-pressed={showPassword}
						onclick={() => (showPassword = !showPassword)}
					>
						{#if showPassword}<AppIcon name="view-off" size={16} />{:else}<AppIcon
								name="view"
								size={16}
							/>{/if}
					</button>
				</div>
			</div>
			{#if error}
				<div
					class="flex items-start gap-2 border-l-4 border-destructive bg-field px-3 py-3 text-sm"
					role="alert"
				>
					<AppIcon name="error-filled" size={16} class="mt-0.5 shrink-0 text-destructive" />
					<span>{error}</span>
				</div>
			{/if}
			<a class="block text-sm underline" href={resolve('/forgot-password')}>Forgot your password?</a
			>
			<Button type="submit" size="lg" class="w-full" disabled={loading}>
				{loading ? 'Signing in…' : 'Sign in'}
				<AppIcon name="arrow-right" size={16} data-icon="inline-end" />
			</Button>
		</form>
	{:else if error}
		<!-- Without the password form, e.g. "sign-in expired" after an identity-provider sign-in. -->
		<div
			class="flex items-start gap-2 border-l-4 border-destructive bg-field px-3 py-3 text-sm"
			role="alert"
		>
			<AppIcon name="error-filled" size={16} class="mt-0.5 shrink-0 text-destructive" />
			<span>{error}</span>
		</div>
	{/if}
	{#if passkeysSupported()}
		<Button
			type="button"
			variant="outline"
			size="lg"
			class="mt-4 w-full"
			onclick={onPasskey}
			disabled={loading}
		>
			Sign in with a passkey
		</Button>
	{/if}
	{#if canRegister}
		<p class="mt-4 text-center text-sm">
			New here?
			<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -->
			<a class="underline" href={registerHref}>Create an account</a>
		</p>
	{/if}
{/snippet}

{#snippet oauthButtons()}
	{#if googleEnabled || ssoEnabled}
		<div class="space-y-4">
			{#if localEnabled}
				<div
					class="flex items-center gap-3 text-xs tracking-widest text-muted-foreground uppercase"
				>
					<span class="h-px flex-1 bg-border-strong/40"></span>
					or
					<span class="h-px flex-1 bg-border-strong/40"></span>
				</div>
			{/if}
			{#if ssoEnabled}
				<Button
					variant="outline"
					size="lg"
					class="w-full"
					href={oauthStartUrl('oidc')}
					type="button"
				>
					Sign in with single sign-on
					<AppIcon name="arrow-right" size={16} data-icon="inline-end" />
				</Button>
			{/if}
			{#if googleEnabled}
				<Button
					variant="outline"
					size="lg"
					class="w-full"
					href={oauthStartUrl('google')}
					type="button"
				>
					Continue with Google
					<AppIcon name="arrow-right" size={16} data-icon="inline-end" />
				</Button>
			{/if}
		</div>
	{/if}
{/snippet}

{#if checking}
	<div class="min-h-screen w-full bg-background" aria-busy="true"></div>
{:else if screen}
	<ScreenView def={screen} forms={{ 'login-form': loginForm, 'oauth-buttons': oauthButtons }} />
{:else}
	<div
		data-part="auth.screen"
		data-screen="login"
		data-layout="builtin"
		class="grid min-h-screen w-full bg-background lg:grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)]"
	>
		<!-- Brand panel: desktop only -->
		<aside
			data-part="auth.aside"
			class="relative hidden flex-col justify-between overflow-hidden bg-[#050a1a] p-12 text-[#f4f4f4] lg:flex"
			style="background-image: url({resolve(
				'/aether-sky.svg'
			)}); background-size: cover; background-position: center;"
			aria-hidden="true"
		>
			<div class="relative flex items-center gap-3">
				{#if brandingStore.logoUrl}
					<img src={brandingStore.logoUrl} alt="" class="size-10 object-contain" />
				{/if}
				<p class="text-sm font-semibold tracking-[0.2em] uppercase">{brandingStore.appName}</p>
			</div>
			<div class="relative max-w-md space-y-4">
				<h2 class="text-5xl leading-[1.05] font-light tracking-tight">
					{brandingStore.loginHeadline}
				</h2>
				<p class="text-base text-[#c6c6c6]">{brandingStore.loginSubtitle}</p>
			</div>
		</aside>

		<main data-part="auth.main" class="flex items-center justify-center px-6 py-12">
			<div class="w-full max-w-sm space-y-8">
				<div class="space-y-3">
					<p
						class="text-xs font-semibold tracking-[0.2em] text-muted-foreground uppercase lg:hidden"
					>
						{brandingStore.appName}
					</p>
					<h1 data-part="auth.heading" class="text-4xl font-light tracking-tight">Sign in</h1>
					<p class="text-sm text-muted-foreground">Use your account credentials to continue.</p>
				</div>

				<div data-part="auth.login-form">{@render loginForm()}</div>

				<div data-part="auth.oauth-buttons">{@render oauthButtons()}</div>

				{#if methods && !localEnabled && !googleEnabled && !ssoEnabled}
					<p class="text-sm text-muted-foreground">No authentication methods are enabled.</p>
				{/if}
			</div>
		</main>
	</div>
{/if}
