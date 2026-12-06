/**
 * Countries (ISO 3166-1 alpha-2) with the currency each uses (ISO 4217): what an organization is
 * asked for at setup and in its settings. Names come from the browser's own locale data.
 */
const CURRENCY_OF: Record<string, string> = {
	AD: 'EUR', AE: 'AED', AF: 'AFN', AG: 'XCD', AL: 'ALL', AM: 'AMD', AO: 'AOA', AR: 'ARS', AT: 'EUR',
	AU: 'AUD', AZ: 'AZN', BA: 'BAM', BB: 'BBD', BD: 'BDT', BE: 'EUR', BF: 'XOF', BG: 'BGN', BH: 'BHD',
	BI: 'BIF', BJ: 'XOF', BN: 'BND', BO: 'BOB', BR: 'BRL', BS: 'BSD', BT: 'BTN', BW: 'BWP', BY: 'BYN',
	BZ: 'BZD', CA: 'CAD', CD: 'CDF', CF: 'XAF', CG: 'XAF', CH: 'CHF', CI: 'XOF', CL: 'CLP', CM: 'XAF',
	CN: 'CNY', CO: 'COP', CR: 'CRC', CU: 'CUP', CV: 'CVE', CY: 'EUR', CZ: 'CZK', DE: 'EUR', DJ: 'DJF',
	DK: 'DKK', DM: 'XCD', DO: 'DOP', DZ: 'DZD', EC: 'USD', EE: 'EUR', EG: 'EGP', ER: 'ERN', ES: 'EUR',
	ET: 'ETB', FI: 'EUR', FJ: 'FJD', FR: 'EUR', GA: 'XAF', GB: 'GBP', GD: 'XCD', GE: 'GEL', GH: 'GHS',
	GM: 'GMD', GN: 'GNF', GQ: 'XAF', GR: 'EUR', GT: 'GTQ', GW: 'XOF', GY: 'GYD', HN: 'HNL', HR: 'EUR',
	HT: 'HTG', HU: 'HUF', ID: 'IDR', IE: 'EUR', IL: 'ILS', IN: 'INR', IQ: 'IQD', IR: 'IRR', IS: 'ISK',
	IT: 'EUR', JM: 'JMD', JO: 'JOD', JP: 'JPY', KE: 'KES', KG: 'KGS', KH: 'KHR', KI: 'AUD', KM: 'KMF',
	KN: 'XCD', KP: 'KPW', KR: 'KRW', KW: 'KWD', KZ: 'KZT', LA: 'LAK', LB: 'LBP', LC: 'XCD', LI: 'CHF',
	LK: 'LKR', LR: 'LRD', LS: 'LSL', LT: 'EUR', LU: 'EUR', LV: 'EUR', LY: 'LYD', MA: 'MAD', MC: 'EUR',
	MD: 'MDL', ME: 'EUR', MG: 'MGA', MH: 'USD', MK: 'MKD', ML: 'XOF', MM: 'MMK', MN: 'MNT', MR: 'MRU',
	MT: 'EUR', MU: 'MUR', MV: 'MVR', MW: 'MWK', MX: 'MXN', MY: 'MYR', MZ: 'MZN', NA: 'NAD', NE: 'XOF',
	NG: 'NGN', NI: 'NIO', NL: 'EUR', NO: 'NOK', NP: 'NPR', NR: 'AUD', NZ: 'NZD', OM: 'OMR', PA: 'PAB',
	PE: 'PEN', PG: 'PGK', PH: 'PHP', PK: 'PKR', PL: 'PLN', PT: 'EUR', PW: 'USD', PY: 'PYG', QA: 'QAR',
	RO: 'RON', RS: 'RSD', RU: 'RUB', RW: 'RWF', SA: 'SAR', SB: 'SBD', SC: 'SCR', SD: 'SDG', SE: 'SEK',
	SG: 'SGD', SI: 'EUR', SK: 'EUR', SL: 'SLE', SM: 'EUR', SN: 'XOF', SO: 'SOS', SR: 'SRD', SS: 'SSP',
	ST: 'STN', SV: 'USD', SY: 'SYP', SZ: 'SZL', TD: 'XAF', TG: 'XOF', TH: 'THB', TJ: 'TJS', TL: 'USD',
	TM: 'TMT', TN: 'TND', TO: 'TOP', TR: 'TRY', TT: 'TTD', TV: 'AUD', TZ: 'TZS', UA: 'UAH', UG: 'UGX',
	US: 'USD', UY: 'UYU', UZ: 'UZS', VA: 'EUR', VC: 'XCD', VE: 'VES', VN: 'VND', VU: 'VUV', WS: 'WST',
	XK: 'EUR', YE: 'YER', ZA: 'ZAR', ZM: 'ZMW', ZW: 'ZWL'
};

export type RegionOption = { code: string; name: string };

const regionNames = new Intl.DisplayNames(['en'], { type: 'region' });
const currencyNames = new Intl.DisplayNames(['en'], { type: 'currency' });

function named(code: string, names: Intl.DisplayNames): string {
	try {
		return names.of(code) ?? code;
	} catch {
		return code;
	}
}

/** Every country, by name. */
export const COUNTRIES: RegionOption[] = Object.keys(CURRENCY_OF)
	.map((code) => ({ code, name: named(code, regionNames) }))
	.sort((a, b) => a.name.localeCompare(b.name));

/** Every currency a country above uses, by code, with its name. */
export const CURRENCIES: RegionOption[] = [...new Set(Object.values(CURRENCY_OF))]
	.sort()
	.map((code) => ({ code, name: `${code} — ${named(code, currencyNames)}` }));

/** The currency a country uses, or an empty string for a code that is not listed. */
export function currencyOfCountry(country: string): string {
	return CURRENCY_OF[country.trim().toUpperCase()] ?? '';
}

/** `Gambia (GM)` for a code, or the code itself when it is not listed. */
export function countryName(code: string | null | undefined): string {
	return code ? named(code.toUpperCase(), regionNames) : '';
}
