/** Web Mercator for a `map` view: places and screen pixels. */

export const TILE = 256;
export const MAX_ZOOM = 19;

export interface Point {
	x: number;
	y: number;
}

/** Where a place is on the whole map drawn at `zoom`, in pixels. */
export function project(lat: number, lon: number, zoom: number): Point {
	const size = TILE * 2 ** zoom;
	const sin = Math.sin((Math.max(-85.0511, Math.min(85.0511, lat)) * Math.PI) / 180);
	return {
		x: ((lon + 180) / 360) * size,
		y: (0.5 - Math.log((1 + sin) / (1 - sin)) / (4 * Math.PI)) * size
	};
}

export function unproject(point: Point, zoom: number): { lat: number; lon: number } {
	const size = TILE * 2 ** zoom;
	return {
		lat: (Math.atan(Math.sinh(Math.PI * (1 - (2 * point.y) / size))) * 180) / Math.PI,
		lon: (point.x / size) * 360 - 180
	};
}

export interface Place {
	lat: number;
	lon: number;
}

/** The centre and the closest zoom that show every place. */
export function fit(places: Place[], width: number, height: number): Place & { zoom: number } {
	if (!places.length) return { lat: 20, lon: 0, zoom: 1 };
	const lats = places.map((p) => p.lat);
	const lons = places.map((p) => p.lon);
	const corner = (zoom: number) => [
		project(Math.max(...lats), Math.min(...lons), zoom),
		project(Math.min(...lats), Math.max(...lons), zoom)
	];
	let zoom = 14;
	while (zoom > 1) {
		const [a, b] = corner(zoom);
		if (b.x - a.x <= width - 64 && b.y - a.y <= height - 64) break;
		zoom--;
	}
	const [a, b] = corner(zoom);
	return { ...unproject({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }, zoom), zoom };
}

/** Spots in rings around a marker, from the top and clockwise: 10 in the first ring, 6 more in each next one. */
export function ring(count: number): Point[] {
	const out: Point[] = [];
	for (let level = 0; out.length < count; level++) {
		const size = Math.min(10 + level * 6, count - out.length);
		for (let i = 0; i < size; i++) {
			const angle = (i / size) * 2 * Math.PI - Math.PI / 2;
			const reach = 60 + level * 36;
			out.push({ x: Math.cos(angle) * reach, y: Math.sin(angle) * reach });
		}
	}
	return out;
}

/** Places close together on screen become one marker. */
export function cluster<T extends Place>(places: T[], zoom: number, reach = 40) {
	const cells = new Map<string, { at: Point; items: T[] }>();
	for (const place of places) {
		const at = project(place.lat, place.lon, zoom);
		const key =
			zoom >= MAX_ZOOM
				? `${at.x},${at.y}`
				: `${Math.floor(at.x / reach)},${Math.floor(at.y / reach)}`;
		const cell = cells.get(key);
		if (cell) cell.items.push(place);
		else cells.set(key, { at, items: [place] });
	}
	return [...cells.values()];
}

/** The tiles covering a view whose top left pixel is `origin`. The map wraps east to west. */
export function tiles(origin: Point, width: number, height: number, zoom: number) {
	const count = 2 ** zoom;
	const out: { key: string; src: string; left: number; top: number }[] = [];
	for (let tx = Math.floor(origin.x / TILE); tx * TILE < origin.x + width; tx++) {
		for (let ty = Math.floor(origin.y / TILE); ty * TILE < origin.y + height; ty++) {
			if (ty < 0 || ty >= count) continue;
			out.push({
				key: `${zoom}/${tx}/${ty}`,
				src: `/api/map/tiles/${zoom}/${((tx % count) + count) % count}/${ty}`,
				left: tx * TILE - origin.x,
				top: ty * TILE - origin.y
			});
		}
	}
	return out;
}
