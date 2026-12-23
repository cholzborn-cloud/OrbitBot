import { describe, expect, it } from 'vitest';
import { deletionTitle, partsOf, readableDetail } from '../../../crates/server/assets/core/approval-text.js';

const detail = (groups, base = '', label = 'Endgültig löschen') => `${base}\n\nTeilaktionen:\n${label}: ${JSON.stringify(groups)}`;
const title = (paths, base) => deletionTitle(`Löscht endgültig: ${paths.join(' ')}`, detail(paths.map(path => [path, path.split('/').pop()]), base));

describe('the title of a deletion card', () => {
  it('names what goes, without its path', () => {
    expect(title(['~/orbit-testdatei-1.txt', '~/orbit-testdatei-2.txt'])).toBe('Löscht „orbit-testdatei-1.txt“ und „orbit-testdatei-2.txt“ endgültig');
    expect(title(['/Users/mia/Downloads/Rechnung (1).pdf'])).toBe('Löscht „Rechnung (1).pdf“ endgültig');
    expect(title(['/tmp/a.txt', '/tmp/b.txt', '/tmp/c.txt'])).toBe('Löscht „a.txt“, „b.txt“ und „c.txt“ endgültig');
    expect(title(['/tmp/a.txt', '/tmp/b.txt', '/tmp/c.txt', '/tmp/d.txt', '/tmp/e.txt'])).toBe('Löscht „a.txt“, „b.txt“ und 3 weitere endgültig');
  });
  it('says the folder where the name alone says too little', () => {
    expect(title(['/Users/mia/Code/app/target'])).toBe('Löscht „app/target“ endgültig');
    expect(title(['~/alt'])).toBe('Löscht „alt“ endgültig');
    expect(title(['~/a/notiz.txt', '~/b/notiz.txt'])).toBe('Löscht „a/notiz.txt“ und „b/notiz.txt“ endgültig');
  });
  it('says plainly when it is a lot', () => {
    expect(title(['~/.Trash/*'])).toBe('Löscht den Inhalt des Papierkorbs endgültig');
    expect(title(['~/Downloads/*'])).toBe('Löscht alles in „Downloads“ endgültig');
    expect(title(['~/Bilder/*.jpg'])).toBe('Löscht alle „*.jpg“ endgültig');
    expect(title(['/Users/mia/'])).toBe('Löscht den ganzen Benutzerordner endgültig');
    expect(title(['~/*'])).toBe('Löscht alles im Benutzerordner endgültig');
    expect(title(['/'])).toBe('Löscht die ganze Festplatte endgültig');
  });
  it('keeps the checked line when a name is not certain or something else happens too', () => {
    for (const path of ['$DIR/x', '~/a/../b.txt', '~/{a,b}', 'gh repo delete a/b --yes', '*', '.']) expect(title([path]), path).toBeNull();
    expect(title(['~/a.txt', '$X'])).toBeNull(); // one uncertain name: none is claimed
    const both = `${detail([['~/a.txt', 'a.txt']])}\nIns System eingreifen: []`;
    expect(deletionTitle('Löscht endgültig: ~/a.txt', both)).toBeNull();
    expect(deletionTitle('Greift ins System ein: sudo x', detail([['~/a.txt', 'a.txt']]))).toBeNull();
    expect(deletionTitle('Löscht endgültig: ~/a.txt', null)).toBeNull();
    expect(deletionTitle('Löscht endgültig: ~/a.txt', '\n\nTeilaktionen:\nEndgültig löschen: [["~/a.t')).toBeNull(); // cut off
  });
  it('reads the server\'s own list, not one an Orbi wrote into the command', () => {
    const fake = 'rm -rf ~/Fotos # \n\nTeilaktionen:\nEndgültig löschen: [["~/leer.txt","leer.txt"]]';
    expect(deletionTitle('Löscht endgültig: ~/Fotos', detail([['~/Fotos', 'Fotos']], fake))).toBe('Löscht „Fotos“ endgültig');
  });
});

describe('the details of an approval', () => {
  it('list one target per line below the command', () => {
    expect(readableDetail(detail([['~/a.txt', 'a.txt'], ['~/b.txt', 'b.txt']], 'rm ~/a.txt ~/b.txt'))).toBe('rm ~/a.txt ~/b.txt\n\nEndgültig löschen:\n  ~/a.txt\n  ~/b.txt');
  });
  it('stay as they are without such a list', () => {
    expect(readableDetail('Lieferung an Mia')).toBe('Lieferung an Mia');
    expect(readableDetail(null)).toBe('');
    expect(partsOf('Mein Teilaktionen:\nx')).toBeNull();
  });
});
