<script lang="ts">
	import { reportError } from '$lib/errors/report';
	import { onMount } from 'svelte';
	import { createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import { COUNTRIES, CURRENCIES } from '$lib/org/regions';
	import OrgLogo from '$lib/components/org/OrgLogo.svelte';
	import {
		clearOrganizationLogo,
		updateOrganization,
		uploadOrganizationLogo,
		type OrganizationProfile
	} from '$lib/org/api';
	import { getOrgDetailContext } from '$lib/org/orgDetailContext';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';

	let { params }: { params: { db: string } } = $props();

	const detail = getOrgDetailContext();
	const client = useQueryClient();
	/** Saving and logo changes answer with the organization as it is now. */
	const change = createMutation(() => ({
		mutationFn: (work: () => Promise<OrganizationProfile>) => work(),
		onSuccess: (next) => {
			detail.setOrganization(next);
			void client.invalidateQueries({ queryKey: ['org', params.db] });
		}
	}));

	let name = $state('');
	let email = $state('');
	let country = $state('');
	let currency = $state('');
	let description = $state('');
	let working = $state(false);
	let logoWorking = $state(false);
	let message = $state<string | null>(null);
	let failed = $state<string | null>(null);
	let logoInput: HTMLInputElement | undefined = $state();

	const org = $derived(detail.organization);
	const created = $derived.by(() => {
		const date = org?.date_created ? new Date(org.date_created) : null;
		return date && !Number.isNaN(date.getTime())
			? date.toLocaleDateString(undefined, { dateStyle: 'medium' })
			: (org?.date_created ?? '') || '—';
	});
	const stats = $derived([
		{ icon: 'users-round', label: 'Members', value: String(org?.member_count ?? 0) },
		{ icon: 'shield-check', label: 'Owner', value: org?.owner_login ?? '—' },
		{ icon: 'calendar-days', label: 'Created', value: created },
		{ icon: 'hard-drive', label: 'Identifier', value: params.db, mono: true }
	]);

	function syncFrom(org: OrganizationProfile | null) {
		if (!org) return;
		name = org.name;
		email = org.email ?? '';
		country = org.country ?? '';
		currency = org.currency ?? '';
		description = org.description ?? '';
	}

	onMount(() => {
		syncFrom(detail.organization);
	});

	$effect(() => {
		syncFrom(detail.organization);
	});

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (working) return;
		working = true;
		failed = null;
		message = null;
		try {
			await change.mutateAsync(() =>
				updateOrganization(params.db, {
					name,
					// Only sent when filled: the address can be changed but not cleared.
					email: email.trim() || undefined,
					// Like the email: changed, not cleared.
					country: country || undefined,
					currency: currency || undefined,
					description,
					set: ['description']
				})
			);
			message = 'Saved.';
		} catch (error) {
			failed = reportError(error, 'Could not save.');
		} finally {
			working = false;
		}
	}

	async function onLogoSelected(event: Event) {
		const input = event.currentTarget as HTMLInputElement;
		const file = input.files?.[0];
		input.value = '';
		if (!file || logoWorking) return;
		logoWorking = true;
		failed = null;
		message = null;
		try {
			await change.mutateAsync(() => uploadOrganizationLogo(params.db, file));
			message = 'Logo updated.';
		} catch (error) {
			failed = reportError(error, 'Could not upload the logo.');
		} finally {
			logoWorking = false;
		}
	}

	async function removeLogo() {
		if (logoWorking) return;
		logoWorking = true;
		failed = null;
		message = null;
		try {
			await change.mutateAsync(() => clearOrganizationLogo(params.db));
			message = 'Logo removed.';
		} catch (error) {
			failed = reportError(error, 'Could not remove the logo.');
		} finally {
			logoWorking = false;
		}
	}
</script>

<div class="w-full flex-1 space-y-6">
	{#if orgStore.isSingle}
		<!-- One organization: the layout shows no header, so this page carries the identity. -->
		<section class="overflow-hidden rounded-xl border border-border bg-card">
			<div
				class="h-24 bg-gradient-to-r from-primary/25 via-primary/10 to-transparent"
				aria-hidden="true"
			></div>
			<div class="-mt-10 flex flex-wrap items-end gap-4 px-6 pb-5">
				<OrgLogo
					logoUrl={org?.logo_url}
					name={org?.name ?? params.db}
					cacheKey={org?.date_updated}
					class="size-20 rounded-xl border-4 border-card bg-card shadow-sm"
				/>
				<div class="min-w-0 flex-1 pb-1">
					<h1 class="truncate text-2xl font-semibold tracking-tight">{org?.name ?? params.db}</h1>
					<p class="text-sm text-muted-foreground">
						{org?.description || org?.email || params.db}
					</p>
				</div>
			</div>
		</section>
	{/if}

	<dl class="grid gap-4 sm:grid-cols-2 xl:grid-cols-4">
		{#each stats as stat (stat.label)}
			<div class="flex items-center gap-3 rounded-xl border border-border bg-card p-4">
				<span
					class="grid size-10 shrink-0 place-items-center rounded-lg bg-primary/10 text-primary"
				>
					<AppIcon name={stat.icon} class="size-5" />
				</span>
				<div class="min-w-0">
					<dt class="text-xs text-muted-foreground">{stat.label}</dt>
					<dd class="truncate font-semibold" class:font-mono={stat.mono} title={stat.value}>
						{stat.value}
					</dd>
				</div>
			</div>
		{/each}
	</dl>

	<div class="grid gap-6 lg:grid-cols-[minmax(0,1fr)_20rem]">
		<form class="rounded-xl border border-border bg-card" onsubmit={save}>
			<div class="border-b border-border px-6 py-4">
				<h2 class="font-semibold">Profile</h2>
				<p class="text-sm text-muted-foreground">How this organization is named and reached.</p>
			</div>
			<div class="space-y-5 px-6 py-5">
				<div class="grid gap-5 md:grid-cols-2">
					<div class="space-y-1.5">
						<Label for="org-detail-name">Name</Label>
						<Input id="org-detail-name" bind:value={name} autocomplete="off" />
					</div>
					<div class="space-y-1.5">
						<Label for="org-detail-email">Email</Label>
						<Input id="org-detail-email" type="email" bind:value={email} autocomplete="off" />
						<p class="text-xs text-muted-foreground">
							The organization's contact address. It is the email of its default company.
						</p>
					</div>
				</div>
				<div class="grid gap-5 md:grid-cols-2">
					<div class="space-y-1.5">
						<Label for="org-detail-country">Country</Label>
						<NativeSelect id="org-detail-country" class="w-full" bind:value={country}>
							<NativeSelectOption value="">Not set</NativeSelectOption>
							{#each COUNTRIES as option (option.code)}
								<NativeSelectOption value={option.code}>{option.name}</NativeSelectOption>
							{/each}
						</NativeSelect>
						<p class="text-xs text-muted-foreground">Where it is established. Payroll and taxes follow it.</p>
					</div>
					<div class="space-y-1.5">
						<Label for="org-detail-currency">Currency</Label>
						<NativeSelect id="org-detail-currency" class="w-full" bind:value={currency}>
							<NativeSelectOption value="">Not set</NativeSelectOption>
							{#each CURRENCIES as option (option.code)}
								<NativeSelectOption value={option.code}>{option.name}</NativeSelectOption>
							{/each}
						</NativeSelect>
						<p class="text-xs text-muted-foreground">The currency its books are kept in. It is the currency of its default company.</p>
					</div>
				</div>
				<div class="space-y-1.5">
					<Label for="org-detail-description">Description</Label>
					<textarea
						id="org-detail-description"
						bind:value={description}
						rows="4"
						class="flex w-full rounded-md border border-input bg-background px-3 py-2 text-sm ring-offset-background placeholder:text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
						placeholder="What this organization is for"></textarea>
				</div>
			</div>
			<div
				class="flex flex-wrap items-center gap-3 rounded-b-xl border-t border-border bg-muted/40 px-6 py-3"
			>
				<Button type="submit" disabled={working}>{working ? 'Saving…' : 'Save changes'}</Button>
				{#if failed}
					<p class="text-sm text-destructive" role="alert">{failed}</p>
				{/if}
				{#if message}
					<p class="text-sm text-primary" role="status">{message}</p>
				{/if}
			</div>
		</form>

		<aside class="self-start rounded-xl border border-border bg-card">
			<div class="border-b border-border px-6 py-4">
				<h2 class="font-semibold">Logo</h2>
				<p class="text-sm text-muted-foreground">
					Upload an image for this organization. Until then, a default mark is shown.
				</p>
			</div>
			<div class="space-y-4 px-6 py-5">
				<button
					type="button"
					class="group mx-auto block rounded-xl outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60"
					disabled={logoWorking}
					onclick={() => logoInput?.click()}
					aria-label={org?.logo_url ? 'Change organization logo' : 'Upload organization logo'}
				>
					<span class="relative block">
						<OrgLogo
							logoUrl={org?.logo_url}
							name={org?.name ?? params.db}
							cacheKey={org?.date_updated}
							class="size-28 rounded-xl transition group-hover:ring-primary/30"
						/>
						<span
							class="pointer-events-none absolute inset-0 flex items-end justify-center rounded-xl bg-black/45 pb-2 text-xs font-medium text-white opacity-0 transition group-hover:opacity-100"
						>
							{logoWorking ? 'Uploading…' : org?.logo_url ? 'Change' : 'Upload'}
						</span>
					</span>
				</button>
				<input
					bind:this={logoInput}
					type="file"
					accept="image/png,image/jpeg,image/webp,image/gif,image/svg+xml,image/x-icon"
					class="sr-only"
					disabled={logoWorking}
					onchange={onLogoSelected}
				/>
				<div class="flex gap-2">
					<Button
						type="button"
						variant="outline"
						size="sm"
						class="flex-1"
						disabled={logoWorking}
						onclick={() => logoInput?.click()}
					>
						{logoWorking ? 'Uploading…' : org?.logo_url ? 'Replace image' : 'Upload image'}
					</Button>
					{#if org?.logo_url}
						<Button
							type="button"
							variant="ghost"
							size="sm"
							class="flex-1"
							disabled={logoWorking}
							onclick={removeLogo}
						>
							Remove
						</Button>
					{/if}
				</div>
				<p class="text-center text-xs text-muted-foreground">
					PNG, JPG, WebP, GIF, SVG or ICO, up to 2 MB.
				</p>
			</div>
		</aside>
	</div>
</div>
