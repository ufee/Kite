import { tr } from '../i18n';

/** Used both for the draft's inline error and for a route rejected by the core. */
export function jumpWords(problem: string, server: string): string {
  switch (problem) {
    case 'missing': return tr('Промежуточный сервер для {server} не найден', { server });
    case 'cycle': return tr('Цикл через {server}', { server });
    case 'unverified': return tr('Сначала подключитесь к {server} и подтвердите ключ хоста', { server });
    default: return tr('Неверные параметры промежуточного сервера {server}', { server });
  }
}
