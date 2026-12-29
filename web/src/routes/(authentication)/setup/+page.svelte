<script lang="ts">
	import { tabName } from '$lib/components/layout/pageTrail.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { resolve } from '$app/paths';
	import { goto } from '$app/navigation';
	import { onMount, tick } from 'svelte';
	import { fly } from 'svelte/transition';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import SetupProgress from '$lib/setup/SetupProgress.svelte';
	import CsrfErrorModal from '$lib/components/errors/CsrfErrorModal.svelte';
	import { CsrfError, loginLocal, ServerUnavailableError } from '$lib/auth/api';
	import { gotoLanding } from '$lib/auth/landing';
	import { announceSessionChanged } from '$lib/auth/session.svelte';
	import { themeStore } from '$lib/theme/themeStore.svelte';
	import { brandingStore } from '$lib/branding/brandingStore.svelte';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import { COUNTRIES, CURRENCIES, countryName, currencyOfCountry } from '$lib/org/regions';
	import BridgeLogo from '$lib/components/bridges/BridgeLogo.svelte';
	import { categoryLabel } from '$lib/apps/categories';
	import {
		fetchSetupBridges,
		fetchSetupStatus,
		logoProblem,
		passwordStrength,
		readLogo,
		runSetup,
		type SetupBridge,
		type SetupStatus
	} from '$lib/setup/api';

	let status = $state<SetupStatus | null>(null);
	let unavailable = $state(false);
	let step = $state(0);
	/** 1 moving forward, -1 back: the new step slides in from that side. */
	let dir = $state(1);
	const slide = $derived({
		x: dir * 28,
		duration: matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 280
	});
	let orgName = $state('');
	let country = $state('');
	let currency = $state('');
	let username = $state('');
	let email = $state('');
	let password = $state('');
	let confirm = $state('');
	let showPassword = $state(false);
	let error = $state('');
	let working = $state(false);
	/** Setup was already running when the page opened (a reload): watch it until it ends. */
	let watching = $state(false);
	let stage = $state(0);
	let done = $state(false);
	let csrf = $state<CsrfError['reason'] | null>(null);
	let form = $state<HTMLFormElement | null>(null);
	let logoFile = $state<File | null>(null);
	let logoPreview = $state('');
	let logoError = $state('');
	let bridgeList = $state<SetupBridge[]>([]);
	let chosen = $state<string[]>([]);
	const progress = $derived(working || done || watching);

	/** An interrupted setup already has its administrator: only the organization is left to ask. */
	const steps = $derived(
		status?.admin_exists
			? [
					{ title: 'Organization', caption: 'Name, country and logo' },
					{ title: 'Bridges', caption: 'Connect services' },
					{ title: 'Review', caption: 'Check and create' }
				]
			: [
					{ title: 'Organization', caption: 'Name, country and logo' },
					{ title: 'Administrator', caption: 'Your sign-in details' },
					{ title: 'Bridges', caption: 'Connect services' },
					{ title: 'Review', caption: 'Check and create' }
				]
	);
	const last = $derived(steps.length - 1);
	const onAdmin = $derived(!status?.admin_exists && step === 1);
	const onBridges = $derived(step === last - 1);
	const grouped = $derived.by(() => {
		const groups = new Map<string, SetupBridge[]>();
		for (const bridge of bridgeList)
			groups.set(bridge.category, [...(groups.get(bridge.category) ?? []), bridge]);
		return [...groups];
	});
	const strength = $derived(passwordStrength(password));
	const strengthLabel = $derived(['', 'Weak', 'Fair', 'Good', 'Strong'][strength]);

	async function load() {
		unavailable = false;
		const found = await fetchSetupStatus();
		if (!found) {
			unavailable = true;
			return;
		}
		if (!found.needs_setup) {
			await goto(resolve('/login'), { replaceState: true });
			return;
		}
		status = found;
		stage = found.stage;
		watching = found.running;
		bridgeList = await fetchSetupBridges();
		chosen = bridgeList.filter((b) => b.enabled_globally).map((b) => b.feature_key);
	}

	/** A country brings its usual currency; it can still be changed. */
	function pickCountry() {
		currency = currencyOfCountry(country) || currency;
	}

	function pickLogo(e: Event) {
		const file = (e.currentTarget as HTMLInputElement).files?.[0] ?? null;
		logoError = file ? logoProblem(file) : '';
		if (logoPreview) URL.revokeObjectURL(logoPreview);
		logoFile = file && !logoError ? file : null;
		logoPreview = logoFile ? URL.createObjectURL(logoFile) : '';
	}

	function removeLogo() {
		logoFile = null;
		logoError = '';
		if (logoPreview) URL.revokeObjectURL(logoPreview);
		logoPreview = '';
	}

	function toggle(key: string) {
		chosen = chosen.includes(key) ? chosen.filter((k) => k !== key) : [...chosen, key];
	}

	onMount(load);

	// While setup runs, follow it. The status answers from memory, so this never disturbs it.
	$effect(() => {
		if (!progress || done) return;
		const timer = setInterval(async () => {
			const now = await fetchSetupStatus();
			if (!now) return; // a hiccup: try again on the next tick
			stage = now.stage;
			if (now.running || working) return;
			if (!now.needs_setup) {
				await goto(resolve('/login'), { replaceState: true });
			} else {
				status = now;
				watching = false;
				error = 'Setup did not finish. The server log says why; you can try again.';
			}
		}, 900);
		return () => clearInterval(timer);
	});

	/** What is wrong with the current step, or an empty string. */
	function problem(at: number): string {
		if (at === 0) {
			const name = orgName.trim();
			if (name.length < 2) return 'Enter your organization name (at least 2 characters).';
			if (!country) return 'Choose the country your organization is established in.';
			if (!currency) return 'Choose the currency your organization keeps its books in.';
			return '';
		}
		if (!status?.admin_exists && at === 1) {
			if (!/^[A-Za-z0-9._-]{3,32}$/.test(username.trim()))
				return 'The username needs 3 to 32 letters, digits, ".", "_" or "-".';
			if (email.trim() && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim()))
				return 'That email address does not look right.';
			if (password.length < 8) return 'The password needs at least 8 characters.';
			if (password !== confirm) return 'The two passwords do not match.';
		}
		return '';
	}

	async function focusFirst() {
		await tick();
		form?.querySelector<HTMLInputElement>('input')?.focus();
	}

	function back() {
		error = '';
		dir = -1;
		step = Math.max(0, step - 1);
		void focusFirst();
	}

	/**
	 * The request failed (the server's request timeout answers 504 while setup is long), but setup
	 * runs on without it: follow it, as after a reload. True when it is running or already done.
	 */
	async function followRunningSetup(): Promise<boolean> {
		const now = await fetchSetupStatus();
		if (!now) return false;
		if (now.running) {
			stage = now.stage;
			watching = true;
			return true;
		}
		if (!now.needs_setup) {
			await goto(resolve('/login'), { replaceState: true });
			return true;
		}
		return false;
	}

	async function onSubmit(e: Event) {
		e.preventDefault();
		error = problem(step);
		if (error) return;
		if (step < last) {
			dir = 1;
			step += 1;
			void focusFirst();
			return;
		}
		working = true;
		try {
			const admin = !status?.admin_exists;
			await runSetup({
				org_name: orgName.trim(),
				country,
				currency,
				...(admin ? { username: username.trim(), password, email: email.trim() || undefined } : {}),
				bridges: chosen,
				logo: logoFile ? await readLogo(logoFile) : undefined
			});
			done = true;
			if (admin) {
				const user = await loginLocal(username.trim(), password);
				if ('mfa' in user) {
					await goto(resolve('/login/verify'), { replaceState: true });
				} else {
					announceSessionChanged();
					await gotoLanding(user, { replaceState: true });
				}
			} else {
				await goto(resolve('/login'));
			}
		} catch (err) {
			if (err instanceof CsrfError) csrf = err.reason;
			else if (await followRunningSetup()) error = '';
			else if (err instanceof ServerUnavailableError) error = 'The server could not be reached.';
			else error = err instanceof Error ? err.message : 'Setup failed';
		} finally {
			working = false;
		}
	}

	tabName(() => 'Set up');
</script>

<CsrfErrorModal bind:reason={csrf} />

{#if progress}
	<SetupProgress {stage} finished={done} />
{/if}

<button
	type="button"
	onclick={() => themeStore.setUserMode(themeStore.isDark ? 'light' : 'dark')}
	aria-label={themeStore.isDark ? 'Use light mode' : 'Use dark mode'}
	title={themeStore.isDark ? 'Light mode' : 'Dark mode'}
	class="fixed top-4 right-4 z-50 flex size-9 items-center justify-center rounded-md border border-border bg-background text-muted-foreground shadow-sm transition outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
>
	<AppIcon name={themeStore.isDark ? 'sun' : 'moon'} class="size-4" />
</button>

<div
	data-part="auth.screen"
	data-screen="setup"
	data-layout="builtin"
	class="grid min-h-screen w-full bg-background lg:grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)]"
>
	<aside
		data-part="auth.aside"
		class="relative hidden flex-col justify-between overflow-hidden bg-[#050a1a] p-12 text-[#f4f4f4] lg:flex"
		style="background-image: url({resolve(
			'/aether-sky.svg'
		)}); background-size: cover; background-position: center;"
	>
		<div class="relative flex items-center gap-4">
			<img
				src={brandingStore.logoUrl || resolve('/logo.svg')}
				alt={brandingStore.appName}
				class="size-14 object-contain drop-shadow-lg"
			/>
			<p class="text-sm font-semibold tracking-[0.2em] uppercase">{brandingStore.appName}</p>
		</div>

		<div class="relative max-w-md space-y-10">
			<div class="space-y-4">
				<h2 class="text-5xl leading-[1.05] font-light tracking-tight">
					Let's set up your workspace.
				</h2>
				<p class="text-base text-[#c6c6c6]">
					Two minutes to name your organization and create the administrator who runs it.
				</p>
			</div>

			<ol class="space-y-6">
				{#each steps as item, index (item.title)}
					{@const complete = done || index < step}
					<li class="flex items-center gap-4" aria-current={index === step ? 'step' : undefined}>
						<span
							class="grid size-9 shrink-0 place-items-center rounded-full border text-sm font-medium transition
								{complete
								? 'border-primary bg-primary text-primary-foreground'
								: index === step
									? 'border-[#f4f4f4] text-[#f4f4f4]'
									: 'border-[#525252] text-[#8d8d8d]'}"
						>
							{#if complete}<AppIcon name="check-circle-filled" size={16} />{:else}{index + 1}{/if}
						</span>
						<span class="space-y-0.5">
							<span
								class="block text-sm font-medium {index > step && !done ? 'text-[#8d8d8d]' : ''}"
							>
								{item.title}
							</span>
							<span class="block text-xs text-[#a8a8a8]">{item.caption}</span>
						</span>
					</li>
				{/each}
			</ol>
		</div>

		<p class="relative text-xs text-[#8d8d8d]">You can change all of this later in the desk.</p>
	</aside>

	<main data-part="auth.main" class="flex items-center justify-center px-6 py-12">
		<div class="w-full max-w-sm space-y-8">
			{#if unavailable}
				<div class="space-y-4">
					<h1 class="text-3xl font-light tracking-tight">Can't reach the server</h1>
					<p class="text-sm text-muted-foreground">
						Setup needs the database. Check that it is running, then try again.
					</p>
					<Button onclick={load}>Try again</Button>
				</div>
			{:else if !status}
				<p class="text-sm text-muted-foreground" aria-live="polite">Loading…</p>
			{:else if done}
				<div class="space-y-4 text-center" aria-live="polite">
					<AppIcon name="check-circle-filled" size={48} class="mx-auto text-primary" />
					<h1 class="text-3xl font-light tracking-tight">You're all set</h1>
					<p class="text-sm text-muted-foreground">Signing you in to {orgName.trim()}…</p>
				</div>
			{:else}
				<div class="space-y-3">
					<div class="lg:hidden">
						<img
							src={brandingStore.logoUrl || resolve('/logo.svg')}
							alt={brandingStore.appName}
							class="mb-4 size-12 object-contain"
						/>
						<p class="text-xs font-semibold tracking-[0.2em] text-muted-foreground uppercase">
							Aether · Step {step + 1} of {steps.length}
						</p>
						<div class="mt-3 h-1 w-full bg-border" aria-hidden="true">
							<div
								class="h-full bg-primary transition-all"
								style="width: {((step + 1) / steps.length) * 100}%"
							></div>
						</div>
					</div>
					{#key step}
						<div class="space-y-3" in:fly={slide}>
							<h1 data-part="auth.heading" class="text-4xl font-light tracking-tight">
								{#if step === 0}Your organization{:else if onAdmin}Create the administrator{:else if onBridges}Choose
									your bridges{:else}Ready to create{/if}
							</h1>
							<p class="text-sm text-muted-foreground">
								{#if step === 0}
									The name your team sees across the app.
								{:else if onAdmin}
									This account manages the organization and is a super user: it looks after the whole server.
								{:else if onBridges}
									Bridges connect Aether to outside services. Switch on the ones you plan to use;
									you add their keys later.
								{:else}
									Check the details, then create your workspace.
								{/if}
							</p>
						</div>
					{/key}
				</div>

				<form class="space-y-5" onsubmit={onSubmit} bind:this={form}>
					{#key step}
						<div class="space-y-5" in:fly={slide}>
							{#if step === 0}
								<div class="space-y-2">
									<Label for="org" class="text-xs text-muted-foreground">Organization name</Label>
									<!-- svelte-ignore a11y_autofocus -->
									<Input
										id="org"
										autocomplete="organization"
										placeholder="Acme Trading Ltd"
										maxlength={100}
										autofocus
										aria-invalid={error ? true : undefined}
										bind:value={orgName}
									/>
								</div>
								<div class="grid grid-cols-2 gap-3">
									<div class="space-y-2">
										<Label for="country" class="text-xs text-muted-foreground">Country</Label>
										<NativeSelect id="country" class="w-full" bind:value={country} onchange={pickCountry}>
											<NativeSelectOption value="">Choose…</NativeSelectOption>
											{#each COUNTRIES as option (option.code)}
												<NativeSelectOption value={option.code}>{option.name}</NativeSelectOption>
											{/each}
										</NativeSelect>
									</div>
									<div class="space-y-2">
										<Label for="currency" class="text-xs text-muted-foreground">Currency</Label>
										<NativeSelect id="currency" class="w-full" bind:value={currency}>
											<NativeSelectOption value="">Choose…</NativeSelectOption>
											{#each CURRENCIES as option (option.code)}
												<NativeSelectOption value={option.code}>{option.name}</NativeSelectOption>
											{/each}
										</NativeSelect>
									</div>
								</div>
								<div class="space-y-2">
									<Label for="logo" class="text-xs text-muted-foreground">
										Logo <span class="text-muted-foreground/70">(optional)</span>
									</Label>
									<div class="flex items-center gap-4">
										<span
											class="grid size-16 shrink-0 place-items-center overflow-hidden border border-dashed border-border bg-field text-muted-foreground"
										>
											{#if logoPreview}
												<img
													src={logoPreview}
													alt="Logo preview"
													class="size-full object-contain"
												/>
											{:else}
												<AppIcon name="building-2" size={24} />
											{/if}
										</span>
										<div class="space-y-1.5">
											<input
												id="logo"
												type="file"
												accept="image/png,image/jpeg,image/webp,image/gif,image/svg+xml,image/x-icon"
												class="block w-full text-xs text-muted-foreground file:mr-3 file:cursor-pointer file:border file:border-border file:bg-background file:px-3 file:py-1.5 file:text-xs file:text-foreground hover:file:bg-accent"
												onchange={pickLogo}
											/>
											{#if logoFile}
												<button type="button" class="text-xs underline" onclick={removeLogo}
													>Remove</button
												>
											{:else}
												<p class="text-xs text-muted-foreground">
													PNG, JPG, SVG or WebP, up to 2 MB.
												</p>
											{/if}
											{#if logoError}<p class="text-xs text-destructive" role="alert">
													{logoError}
												</p>{/if}
										</div>
									</div>
								</div>
							{:else if onAdmin}
								<div class="space-y-2">
									<Label for="username" class="text-xs text-muted-foreground">Username</Label>
									<!-- svelte-ignore a11y_autofocus -->
									<Input
										id="username"
										autocomplete="username"
										placeholder="admin"
										maxlength={32}
										autofocus
										aria-invalid={error ? true : undefined}
										bind:value={username}
									/>
								</div>
								<div class="space-y-2">
									<Label for="email" class="text-xs text-muted-foreground">
										Email <span class="text-muted-foreground/70">(optional)</span>
									</Label>
									<Input
										id="email"
										type="email"
										autocomplete="email"
										placeholder="you@example.com"
										bind:value={email}
									/>
								</div>
								<div class="space-y-2">
									<Label for="password" class="text-xs text-muted-foreground">Password</Label>
									<div class="relative">
										<Input
											id="password"
											type={showPassword ? 'text' : 'password'}
											autocomplete="new-password"
											class="pr-12"
											aria-invalid={error ? true : undefined}
											bind:value={password}
										/>
										<button
											type="button"
											class="absolute inset-y-0 right-0 grid w-10 place-items-center text-muted-foreground hover:text-foreground focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
											aria-label={showPassword ? 'Hide password' : 'Show password'}
											aria-pressed={showPassword}
											onclick={() => (showPassword = !showPassword)}
										>
											<AppIcon name={showPassword ? 'view-off' : 'view'} size={16} />
										</button>
									</div>
									{#if password}
										<div class="flex items-center gap-3" aria-live="polite">
											<div class="flex flex-1 gap-1" aria-hidden="true">
												{#each [1, 2, 3, 4] as bar (bar)}
													<span
														class="h-1 flex-1 transition-colors {bar <= strength
															? strength === 1
																? 'bg-destructive'
																: 'bg-primary'
															: 'bg-border'}"
													></span>
												{/each}
											</div>
											<span class="w-12 text-xs text-muted-foreground">{strengthLabel}</span>
										</div>
									{/if}
								</div>
								<div class="space-y-2">
									<Label for="confirm" class="text-xs text-muted-foreground">Confirm password</Label
									>
									<Input
										id="confirm"
										type={showPassword ? 'text' : 'password'}
										autocomplete="new-password"
										aria-invalid={error ? true : undefined}
										bind:value={confirm}
									/>
								</div>
							{:else if onBridges}
								{#if bridgeList.length === 0}
									<p class="text-sm text-muted-foreground">
										No bridges are available yet. You can add them later in the desk.
									</p>
								{:else}
									<div class="max-h-[22rem] space-y-5 overflow-y-auto pr-1">
										{#each grouped as [group, items] (group)}
											<fieldset class="space-y-2">
												<legend class="text-xs font-semibold text-muted-foreground"
													>{categoryLabel(group)}</legend
												>
												{#each items as bridge (bridge.feature_key)}
													{@const on = chosen.includes(bridge.feature_key)}
													<button
														type="button"
														aria-pressed={on}
														onclick={() => toggle(bridge.feature_key)}
														class="flex w-full items-center gap-3 border p-3 text-left transition outline-none focus-visible:ring-2 focus-visible:ring-ring {on
															? 'border-primary bg-primary/5'
															: 'border-border bg-field hover:bg-accent'}"
													>
														<BridgeLogo featureKey={bridge.feature_key} label={bridge.label} />
														<span class="min-w-0 flex-1">
															<span class="block truncate text-sm font-medium">{bridge.label}</span>
															{#if bridge.description && bridge.description !== bridge.label}
																<span class="line-clamp-1 block text-xs text-muted-foreground"
																	>{bridge.description}</span
																>
															{/if}
														</span>
														<span
															class="grid size-5 shrink-0 place-items-center border {on
																? 'border-primary bg-primary text-primary-foreground'
																: 'border-border'}"
														>
															{#if on}<AppIcon name="check" size={14} />{/if}
														</span>
													</button>
												{/each}
											</fieldset>
										{/each}
									</div>
									<p class="text-xs text-muted-foreground">{chosen.length} selected</p>
								{/if}
							{:else}
								<dl class="divide-y divide-border border border-border bg-field text-sm">
									<div class="flex items-center gap-3 p-4">
										{#if logoPreview}
											<img src={logoPreview} alt="" class="size-[18px] shrink-0 object-contain" />
										{:else}
											<AppIcon name="building-2" size={18} class="shrink-0 text-muted-foreground" />
										{/if}
										<div class="min-w-0">
											<dt class="text-xs text-muted-foreground">Organization</dt>
											<dd class="truncate font-medium">{orgName.trim()}</dd>
										</div>
									</div>
									<div class="flex items-center gap-3 p-4">
										<AppIcon name="globe" size={18} class="shrink-0 text-muted-foreground" />
										<div class="min-w-0">
											<dt class="text-xs text-muted-foreground">Country and currency</dt>
											<dd class="truncate font-medium">{countryName(country)} · {currency}</dd>
										</div>
									</div>
									{#if !status.admin_exists}
										<div class="flex items-center gap-3 p-4">
											<AppIcon
												name="shield-check"
												size={18}
												class="shrink-0 text-muted-foreground"
											/>
											<div class="min-w-0">
												<dt class="text-xs text-muted-foreground">Administrator</dt>
												<dd class="truncate font-medium">{username.trim()}</dd>
											</div>
										</div>
									{:else}
										<div class="p-4 text-muted-foreground">
											An administrator account already exists; it will own this organization.
										</div>
									{/if}
									<div class="flex items-center gap-3 p-4">
										<AppIcon name="plug" size={18} class="shrink-0 text-muted-foreground" />
										<div class="min-w-0">
											<dt class="text-xs text-muted-foreground">Bridges</dt>
											<dd class="font-medium">
												{chosen.length === 0 ? 'None for now' : `${chosen.length} enabled`}
											</dd>
										</div>
									</div>
								</dl>
							{/if}
						</div>
					{/key}

					{#if error}
						<div
							class="flex items-start gap-2 border-l-4 border-destructive bg-field px-3 py-3 text-sm"
							role="alert"
						>
							<AppIcon name="error-filled" size={16} class="mt-0.5 shrink-0 text-destructive" />
							<span>{error}</span>
						</div>
					{/if}

					<div class="flex gap-3 pt-1">
						{#if step > 0}
							<Button type="button" variant="outline" size="lg" onclick={back} disabled={working}>
								<AppIcon name="arrow-left" size={16} data-icon="inline-start" />
								Back
							</Button>
						{/if}
						<Button type="submit" size="lg" class="flex-1" disabled={working}>
							{#if step < last}
								Continue
							{:else}
								{working ? 'Creating…' : 'Create workspace'}
							{/if}
							<AppIcon name="arrow-right" size={16} data-icon="inline-end" />
						</Button>
					</div>
				</form>
			{/if}
		</div>
	</main>
</div>
