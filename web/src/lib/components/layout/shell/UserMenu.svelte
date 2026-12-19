<script lang="ts">
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import * as DropdownMenu from '$lib/components/ui/dropdown-menu/index.js';
	import UserAvatar from '$lib/components/auth/UserAvatar.svelte';
	import { authSession } from '$lib/auth/session.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { themeStore } from '$lib/theme/themeStore.svelte';
	import { m } from '$lib/paraglide/messages';
	import { companyStore } from '$lib/company/companyStore.svelte';

	let { tone = 'light' }: { tone?: 'light' | 'on-primary' } = $props();

	const user = $derived(authSession.me?.user ?? null);
	const name = $derived(user?.display_name || user?.username || user?.email || 'Account');

	/** Something to show between the common entries and the theme row. */
	const hasWorkspaceLinks = $derived(
		authSession.isDeveloper || authSession.canManageUsers || authSession.canManageOrg
	);

	const themeModes = [
		{ mode: 'light', icon: 'sun', label: 'Light' },
		{ mode: 'dark', icon: 'moon', label: 'Dark' },
		{ mode: 'system', icon: 'monitor', label: 'System' }
	] as const;

	async function signOut() {
		await authSession.signOut();
		await goto(resolve('/login'));
	}
</script>

{#if user}
	<DropdownMenu.Root>
		<DropdownMenu.Trigger>
			{#snippet child({ props })}
				<button
					{...props}
					type="button"
					aria-label="Account menu"
					class="flex size-9 cursor-pointer items-center justify-center rounded-full outline-none {tone ===
					'on-primary'
						? 'hover:ring-2 hover:ring-region-hover'
						: 'hover:opacity-90'}"
				>
					<UserAvatar
						{name}
						avatarUrl={user.avatar_url}
						class="size-9 text-xs font-semibold"
						fallbackClass={tone === 'on-primary'
							? 'bg-region-hover text-region-hover-foreground'
							: 'bg-primary text-primary-foreground'}
					/>
				</button>
			{/snippet}
		</DropdownMenu.Trigger>
		<DropdownMenu.Content align="end" class="max-h-(--account-menu-height) w-64">
			<DropdownMenu.Label class="space-y-0.5 font-normal">
				<p class="text-sm font-medium">{name}</p>
				{#if user.email}<p class="text-xs text-muted-foreground">{user.email}</p>{/if}
				{#if authSession.isDeveloper}
					<p class="pt-1 text-xs font-semibold tracking-widest text-primary uppercase">
						{authSession.isSuperUser ? 'Super user' : 'Developer'}
					</p>
				{/if}
			</DropdownMenu.Label>
			<DropdownMenu.Separator />
			<DropdownMenu.Item onclick={() => goto(resolve('/profile'))}>
				<AppIcon name="user" /> Profile
			</DropdownMenu.Item>
			{#if companyStore.canSwitch}
				<DropdownMenu.Item onclick={() => companyStore.openSwitcher()}>
					<AppIcon name="building-2" />
					<span class="flex min-w-0 flex-1 flex-col">
						<span>Switch company</span>
						{#if companyStore.currentName}
							<span class="truncate text-xs text-muted-foreground">{companyStore.currentName}</span>
						{/if}
					</span>
				</DropdownMenu.Item>
			{/if}
			<DropdownMenu.Item onclick={() => goto(resolve('/manuals'))}>
				<AppIcon name="book" />
				{m.manuals_title()}
			</DropdownMenu.Item>
			<!-- Only the places to go from here: the tools are in the desk's own sidebar. -->
			{#if hasWorkspaceLinks}
				<DropdownMenu.Separator />
			{/if}
			{#if authSession.isSuperUser}
				<DropdownMenu.Item onclick={() => goto(resolve('/system-administration'))}>
					<AppIcon name="building-2" /> Administration
				</DropdownMenu.Item>
				<DropdownMenu.Item onclick={() => goto(resolve('/desk'))}>
					<AppIcon name="wrench" /> Desk
				</DropdownMenu.Item>
			{:else}
				{#if authSession.canManageUsers}
					<DropdownMenu.Item onclick={() => goto(resolve('/users'))}>
						<AppIcon name="users" /> Users
					</DropdownMenu.Item>
					<DropdownMenu.Item onclick={() => goto(resolve('/roles'))}>
						<AppIcon name="shield" /> Roles
					</DropdownMenu.Item>
				{/if}
				{#if authSession.isDeveloper}
					<DropdownMenu.Item onclick={() => goto(resolve('/desk/studio'))}>
						<AppIcon name="wrench" /> Developer tools
					</DropdownMenu.Item>
				{/if}
			{/if}
			{#if authSession.canManageOrg}
				<DropdownMenu.Item onclick={() => goto(resolve('/desk/settings'))}>
					<AppIcon name="settings" /> Settings
				</DropdownMenu.Item>
			{/if}
			<DropdownMenu.Separator />
			<div class="flex items-center justify-between px-2 py-1.5">
				<span class="text-xs text-muted-foreground">Theme</span>
				<div role="group" aria-label="Theme" class="flex gap-1">
					{#each themeModes as option (option.mode)}
						{@const active = (themeStore.userMode ?? 'system') === option.mode}
						<button
							type="button"
							title={option.label}
							aria-label={option.label}
							aria-pressed={active}
							onclick={() => themeStore.setUserMode(option.mode === 'system' ? null : option.mode)}
							class="grid size-7 place-items-center rounded-md outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring {active
								? 'bg-accent text-foreground'
								: 'text-muted-foreground'}"
						>
							<AppIcon name={option.icon} size={14} />
						</button>
					{/each}
				</div>
			</div>
			<DropdownMenu.Separator />
			<DropdownMenu.Item onclick={signOut}>Sign out</DropdownMenu.Item>
		</DropdownMenu.Content>
	</DropdownMenu.Root>
{/if}
