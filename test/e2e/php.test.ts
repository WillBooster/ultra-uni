import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { format } from '../helpers/worker';

test('lays out a PHP class and separates its declarations independently of input spacing', async () => {
  const source = `<?php declare(strict_types=1);namespace Store;use DateTimeImmutable;#[Route('/orders')]final class Orders{public function summarize(array $orders,int $limit=10):array{$rows=[];foreach($orders as $order){if($order->visible()){$rows[]=['id'=>$order->id,'label'=>$order->name??'Guest'];}else{continue;}}return array_slice($rows,0,$limit);}}`;
  const expected = `<?php
declare(strict_types=1);

namespace Store;

use DateTimeImmutable;

#[Route('/orders')]
final class Orders
{
    public function summarize(array $orders, int $limit = 10): array
    {
        $rows = [];
        foreach ($orders as $order) {
            if ($order->visible()) {
                $rows[] = ['id' => $order->id, 'label' => $order->name ?? 'Guest'];
            } else {
                continue;
            }
        }
        return array_slice($rows, 0, $limit);
    }
}
`;
  expect(await format('php', source)).toBe(expected);
  expect(await format('php', expected)).toBe(expected);
});

test('breaks long parameter lists and array entries, keeping the original commas', async () => {
  const source = `<?php function colors(string $messageForAllCustomersOfTheShop,DateTimeImmutable $startingDateOfTheOffer,array $preferences):array{return ['id'=> $preferences['id'],'active'=> $startingDateOfTheOffer < new DateTimeImmutable(),'label'=>$messageForAllCustomersOfTheShop];}`;
  const expected = `<?php

function colors(
    string $messageForAllCustomersOfTheShop,
    DateTimeImmutable $startingDateOfTheOffer,
    array $preferences
): array {
    return [
        'id' => $preferences['id'],
        'active' => $startingDateOfTheOffer < new DateTimeImmutable(),
        'label' => $messageForAllCustomersOfTheShop
    ];
}
`;
  expect(await format('php', source)).toBe(expected);
  expect(await format('php', expected)).toBe(expected);
});

test('keeps a suppressed PHP statement on its line and formats the next one', async () => {
  const protectedLine =
    '$info=missing($oneVeryLongVariableName,$anotherEquallyLongVariableName,$thisOneIsAlsoQuiteLongForAName,$andOneMore);';
  const start = `<?php
// @phpstan-ignore-next-line
${protectedLine}
`;
  expect(await format('php', start + 'echo  $info;')).toBe(start + 'echo $info;\n');
});

test('keeps the rendered bytes around PHP islands', async () => {
  const source = "<?php $user=['name'=>'guest']; ?><i>  <?= $user[ 'name' ] ?>   </i>\r\n";
  expect(await format('php', source)).toBe("<?php $user = ['name' => 'guest']; ?><i>  <?= $user['name'] ?>   </i>\r\n");
});

test('wraps long concatenations even when adjacent PHP tags terminate a statement', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'yii2-exception.php');
  const output = await format('php', readFileSync(file, 'utf8'));
  expect(output).toContain('$this->beginPage() ?>\n<?php');
  expect(output).toContain("'<span>'\n            . $handler->createHttpStatusLink(");
});

test('keeps the translator comment on its conditional branch on a second pass', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'wordpress-block.php');
  const output = await format('php', readFileSync(file, 'utf8'));
  expect(output).toContain('? // translators:');
  expect(await format('php', String(output))).toBe(output);
});

test('keeps a relative PHP source location pointing at the controller call', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'symfony-HttpKernel.php');
  const lines = String(await format('php', readFileSync(file, 'utf8'))).split('\n');
  const origin = lines.findIndex((line) => line.includes('__LINE__ - 17'));
  expect(lines[origin - 17]).toContain('$response = $controller(...$arguments)');
});

test('wraps WordPress static declarations and preserves assignment and operand comments', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'wordpress-formatting.php');
  const output = await format('php', readFileSync(file, 'utf8'));
  expect(output).toContain('static $static_characters = null,\n        $static_replacements = null,');
  expect(output).toContain(`$html_regex =
            // Needs replaced with wp_html_split() per Shortcode API Roadmap.
            '<' // Find start of element.`);
  expect(await format('php', String(output))).toBe(output);
});

test('keeps each unset operand on its own line after a trailing comma', async () => {
  const file = path.join(import.meta.dirname, '..', 'fixtures', 'oss', 'doctrine-UnitOfWork.php');
  const output = await format('php', readFileSync(file, 'utf8'));
  expect(output).toContain(`unset(
                $this->entityDeletions[$oid],
                $this->entityIdentifiers[$oid],
                $this->originalEntityData[$oid],
                $this->entityStates[$oid],
                $this->partialObjectLoadedFields[$oid],
            );`);
});

test('uses the trailing comma to decide whether a short unset list should wrap', async () => {
  expect(await format('php', '<?php unset($a,$b,);')).toBe('<?php unset(\n    $a,\n    $b,\n);\n');
  expect(await format('php', '<?php unset($a,$b);')).toBe('<?php unset($a, $b);\n');
});
