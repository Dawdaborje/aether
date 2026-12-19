import { apiFetch } from '$lib/api/client';
export type CatalogItem = {
	key: string;
	label: string;
	value: unknown;
	source: 'global' | 'org' | string;
	description?: string | null;
	long_description?: string | null;
	value_type: 'string' | 'boolean' | 'number' | 'list' | 'json' | 'secret' | string;
	/** An API key or password: `value` is always blank; `has_value` says whether one is saved. */
	secret?: boolean;
	has_value?: boolean;
};

export type CatalogGroup = {
	id: string;
	slug: string;
	label: string;
	color?: string | null;
	icon?: string | null;
	icon_type?: string | null;
	items: CatalogItem[];
};

export type SettingsCatalog = {
	groups: CatalogGroup[];
	org?: string | null;
};

/** Which settings are meant: the ones every organization starts from, or the current organization's own. */
export type SettingsScope = 'global' | 'organization';

/** Where each level is edited. */
export const settingsHome = {
	global: '/system-administration/settings',
	organization: '/desk/settings'
} as const;

/** What the settings layout gives the pages inside it. */
export type SettingsContext = {
	scope: SettingsScope;
	groups: CatalogGroup[];
	setGroups: (groups: CatalogGroup[]) => void;
	/** On the global level: how many organizations have their own value, by key. */
	overrides?: Record<string, number>;
};

export async function fetchSettingsCatalog(scope: SettingsScope): Promise<SettingsCatalog> {
	const res = await apiFetch(`/api/settings/catalog?scope=${scope}`);
	if (!res.ok) {
		throw new Error(`The settings could not be loaded (${res.status}).`);
	}
	return res.json();
}

/** How many organizations have their own value for each setting; unchanged settings are left out. */
export async function fetchSettingOverrides(): Promise<Record<string, number>> {
	const res = await apiFetch('/api/settings/overrides');
	if (!res.ok) {
		throw new Error(`The organizations' own settings could not be counted (${res.status}).`);
	}
	return res.json();
}

export function updateSetting(
	scope: SettingsScope,
	key: string,
	value: unknown
): Promise<CatalogItem> {
	return changeSetting(scope, key, {
		method: 'PUT',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify({ value })
	});
}

/** Remove the organization's own value; the answer is the global one, which applies again. */
export function useGlobalSetting(key: string): Promise<CatalogItem> {
	return changeSetting('organization', key, { method: 'DELETE' });
}

async function changeSetting(
	scope: SettingsScope,
	key: string,
	init: RequestInit
): Promise<CatalogItem> {
	const res = await apiFetch(`/api/settings/${encodeURIComponent(key)}?scope=${scope}`, {
		credentials: 'include',
		...init
	});
	const body = await res.json().catch(() => ({}));
	if (!res.ok) {
		throw new Error(body.error ?? 'Failed to save setting');
	}
	return {
		key: body.key,
		label: key,
		value: body.value,
		source: body.source,
		secret: body.secret === true,
		has_value: body.has_value === true,
		value_type: body.secret === true
			? 'secret'
			: Array.isArray(body.value)
			? 'list'
			: typeof body.value === 'boolean'
				? 'boolean'
				: typeof body.value === 'number'
					? 'number'
					: typeof body.value === 'object'
						? 'json'
						: 'string'
	};
}
