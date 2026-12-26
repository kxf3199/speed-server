import { reactive } from 'vue';

function current(): string {
  const hash = window.location.hash.replace(/^#/, '');
  return hash || '/register';
}

export const route = reactive({ path: current() });

window.addEventListener('hashchange', () => {
  route.path = current();
});

export function go(path: string): void {
  if (current() === path) {
    route.path = path;
  } else {
    window.location.hash = path;
  }
}

export function pathOnly(path: string): string {
  return path.split('?')[0];
}

export function queryParam(path: string, name: string): string {
  const query = path.split('?')[1] ?? '';
  const params = new URLSearchParams(query);
  return params.get(name) ?? '';
}
