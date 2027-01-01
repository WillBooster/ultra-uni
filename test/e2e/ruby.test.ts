import { readFileSync } from 'node:fs';
import path from 'node:path';

import { expect, test } from 'vitest';

import { format as formatCode } from '../helpers/worker';

function format(source: string): Promise<unknown> {
  return formatCode('ruby', source);
}

const formatted = String.raw`# frozen_string_literal: true

require "json"

module Shop
  RATES = { standard: 0.2, reduced: 0.05 }.freeze
  PRIMES = [
    2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97, 101, 103, 107, 109,
    113,
  ]

  class Order < Record
    include Comparable

    validates :name, presence: true
    scope :open, -> { where(closed: false) }

    def initialize(lines, *rest, customer:, rate: RATES[:standard], **options, &block)
      @lines = lines
      @customer = customer
      raise ArgumentError, "no lines" if lines.empty?
    end

    def total = @lines.sum(&:price) * (1 + rate) ** 2

    def overdue
      Shop::Order
        .where(customer: @customer, status: "open")
        .reject { |order| order.lines.empty? || order.cancelled? }
        .sort_by { |order| [-order.total, order.name] }
    end

    def send_reminder
      if @customer.important? && @customer.email && !@customer.unsubscribed? ||
          @lines.any? { |line| line.price > 10_000 }
        client.post(
          "/reminders",
          headers: { "Accept" => "text/html" },
          body: { name: @customer.name, lines: @lines.map(&:to_h) },
        )
      end
    rescue Timeout::Error, IOError => error
      logger.warn "Failed: #{error.message}"
      retry if (tries += 1) < 3
    ensure
      client.close
    end

    private

    def label
      case @lines.size
      when 0 then "empty"
      when 1, 2 then "small"
      else "large"
      end
    end
  end
end

result = orders.group_by(&:customer).each_with_object({}) do |(customer, items), totals|
  totals[customer] = items.sum(&:total)
end
kind =
  if result.empty?
    :none
  else
    :some
  end
puts -1.abs, foo[1], %w[a b].map { |x| x.upcase }, kind ? 1 : 2
`;

test('formats Ruby the same however it was laid out', async () => {
  const flat = formatted.replaceAll(/^ +/gm, '');
  const spread = formatted.replaceAll(/([[(])(?=[^\s)\]}])/g, '$1\r\n  ').replaceAll('  def', '\tdef');
  expect(await format(formatted)).toBe(formatted);
  expect(await format(flat)).toBe(formatted);
  expect(await format(spread)).toBe(formatted);
});

test('formats code that beginners write', async () => {
  const source = `def gcd a,b;b==0?a:gcd(b,a%b);end
for i in 1..15 do
if(i%15==0)then puts 'FizzBuzz' elsif i%3==0 then puts 'Fizz' else puts i end
end
[3,1,2].sort.each{|x| y=x*2;puts "#{x}: #{y}"}
`;
  expect(await format(source)).toBe(`def gcd(a, b)
  b == 0 ? a : gcd(b, a % b)
end

for i in 1..15
  if i % 15 == 0
    puts "FizzBuzz"
  elsif i % 3 == 0
    puts "Fizz"
  else
    puts i
  end
end
[3, 1, 2].sort.each { |x|
  y = x * 2
  puts "#{x}: #{y}"
}
`);
});

test('keeps the text of heredocs', async () => {
  const source = String.raw`def f
      call(<<~ONE, <<-'TWO'.strip, 1)
   a #{x}
     b
ONE
 raw #{x}
   TWO
end
puts <<A
  kept
A
`;
  expect(await format(source)).toBe(String.raw`def f
  call(<<~ONE, <<-'TWO'.strip, 1)
    a #{x}
      b
  ONE
 raw #{x}
  TWO
end

puts <<A
  kept
A
`);
});

test('keeps what spaces, braces, and quotes mean in Ruby', async () => {
  const source = String.raw`foo -1
foo - 1
foo [1]
p (1), 2
puts [1, 2].map do |x|
  x
end
puts 'a\d', '#{x}', 'it\'s', :"a b", { 'k' => 1, :s => 2, t: 3 }
x = (a and b)
while (line = gets)
  p line
end
`;
  expect(await format(source)).toBe(source.replace(String.raw`'it\'s'`, `"it's"`).replace("'k'", '"k"'));
});

test('keeps every comment and the statements that comments protect', async () => {
  const source = `=begin
  Kept as written.
=end
value = [ # opening
  1, # one
  # before two
  2 # two
  # last
]
orders # all
  .open # only open
  # sorted by total
  .sort_by(&:total)
def f(a, # first
      b) # header
  # start
  if a then b # yes
  # before else
  else # no
    c
  end
  # end
end
matrix = [1,0] + # odd
  [0,1]
# ultra-uni-ignore
table = [ 1,   2 ]
result = some_method_with_a_long_name(the_first_argument, the_second_argument, the_third_argument) # rubocop:disable Layout/LineLength
`;
  expect(await format(source)).toBe(`=begin
  Kept as written.
=end
value = [ # opening
  1, # one
  # before two
  2, # two
  # last
]
orders # all
  .open # only open
  # sorted by total
  .sort_by(&:total)

def f(
  a, # first
  b
) # header
  # start
  if a
    b # yes
  # before else
  else # no
    c
  end
  # end
end

matrix =
  [1, 0] + # odd
  [0, 1]
# ultra-uni-ignore
table = [ 1,   2 ]
result = some_method_with_a_long_name(the_first_argument, the_second_argument, the_third_argument) # rubocop:disable Layout/LineLength
`);
});

test('moves a condition to the front only where no variable depends on its place', async () => {
  const call =
    'notify(customer, "A message that is long enough to fill most of the line of this statement, which has room for more")';
  expect(await format(`${call} if customer.active?\n`)).toBe(`if customer.active?\n  ${call}\nend\n`);
  const source = `${call} if customer = find(1)\n`;
  expect(await format(source)).toBe(`notify(
  customer,
  "A message that is long enough to fill most of the line of this statement, which has room for more"
) if customer = find(1)
`);
});

test('formats a real program of a beginner', async () => {
  expect(await formatFixture('codewars-katas-sudoku.rb')).toContain(`
  puzzle.each { |r| fail("invalid puzzle") if invalid_row(r) }
  (0..9).each { |i| fail("invalid puzzle") if invalid_row(col_arr(puzzle, i)) }
  (0..3).each { |i| (0..3).each { |j| fail("invalid puzzle") if invalid_row(square_arr(puzzle, i, j)) } }
`);
});

test('ignores an empty first statement when fitting a block on one line', async () => {
  const output = await formatFixture('puppet-appdmg.rb');
  expect(output).toContain('.select { |mountloc| mountloc }');
  expect(await format(String(output))).toBe(output);
});

test('keeps the Rack options marker on the config line', async () => {
  expect(await formatFixture('microkube-config.ru')).toContain(
    '#\\ -s Puma --host 0.0.0.0 -p 1337 -E production\n\nrequire_relative "lib/microkube/webhook"'
  );
});

test('keeps the RDoc modifier on the method definition line', async () => {
  const output = await formatFixture('drb-ssl.rb');
  expect(output).toContain('def stream; @ssl; end # :nodoc:');
  expect(output).toContain('def accept # :nodoc:\n      begin\n        while true');
});

test('keeps RDoc modifiers outside parentheses on a bare parameter list', async () => {
  const output = await formatFixture('rdoc-ruby.rb');
  expect(output).toContain('def parse_class_regular container, declaration_context, single, # :nodoc:');
  expect(output).toContain('superclass = "::Object"');
});

test('keeps a constant under its first-line RDoc modifier and the modifier after a list of values', async () => {
  const output = await formatFixture('fileutils-fileutils.rb');
  expect(output).toContain('def _do_nothing(*); end');
  expect(output).toContain('METHODS = singleton_methods() - [:private_module_function,                  # :nodoc:');
  expect(await formatFixture('rails-application.rb')).toContain(':app_env_config].freeze # :nodoc:');
});

test('formats the body of a struct whose declaration has an RDoc modifier', async () => {
  const output = await formatFixture('model-attribute_registration.rb');
  expect(output).toContain('PendingType = Struct.new(:name, :type) do # :nodoc:');
  expect(output).toContain(
    'attributes[name] = attribute.with_type(type ? type_under_outermost(attribute.type) : attribute.type)\n'
  );
});

test('keeps a modifier inside the final argument on the line of the constant', async () => {
  const output = await formatFixture('rubygems-tar_header.rb');
  expect(output).toContain('EMPTY = new({ # :nodoc:');
  expect(output).toContain('PACK_FORMAT = (\n    "a100" + # name');
});

test('keeps the RDoc yield modifier with the final parameter of a multiline method header', async () => {
  expect(await formatFixture('net-ftp.rb')).toContain(
    'def getbinaryfile(remotefile, localfile = File.basename(remotefile), blocksize = DEFAULT_BLOCKSIZE, &block) # :yield: data'
  );
});

test('separates a comment introducing the next case from the previous branch', async () => {
  expect(await formatFixture('rubygems-specification.rb')).toContain(
    'when Gem::Platform\n      @new_platform = platform\n\n    # legacy constants'
  );
});

test('keeps a comment after a final semicolon on its statement', async () => {
  expect(await formatFixture('squib-embedding_utils.rb')).toContain('if idx.nil?\n            break # done searching');
});

test('counts the newline inside an embedded document before a case clause', async () => {
  expect(await formatFixture('macruby-xpath_parser.rb')).toContain(
    '=end\n\n        when :descendant_or_self\n          rv = descendant_or_self(path_stack, nodeset)'
  );
});

test('keeps the clause comment above the embedded document that follows it', async () => {
  expect(await formatFixture('tk-variable.rb')).toContain('self.value\n      #    elsif val.kind_of?(Array)\n=begin');
});

test('keeps braces after a constant assignment so RDoc keeps the enclosing class', async () => {
  const output = await formatFixture('tk-variable.rb');
  expect(output).toContain(
    '(Tk_VARIABLE_ID = ["v".freeze, "00000"]).instance_eval {\n    @mutex = Mutex.new\n\n    def mutex\n'
  );
  expect(output).toContain('TkCore::INTERP.init_ip_env {\n');
});

test('keeps an embedded document inside the final conditional branch', async () => {
  const output = await formatFixture('rubytk-tk.rb');
  expect(output).toContain('else\n            RUN_EVENTLOOP_ON_MAIN_THREAD = false\n=begin\n            ip.delete');
  expect(output).toContain('INTERP_THREAD = Thread.new {');
});

test('keeps comments inside empty clauses', async () => {
  expect(await formatFixture('minitest-server_plugin.rb')).toContain('when Minitest::Skip\n        # do nothing');
  expect(await formatFixture('chaipcr-experiments_controller.rb')).toContain('ensure\n      #      connection.close');
});

test('keeps the code covered by a checker directive together', async () => {
  expect(await formatFixture('bundler-rubygems_ext.rb')).toContain(
    '@bundler_extension_dir ||= if source.respond_to?(:extension_dir_name) # rubocop:disable Naming/MemoizedInstanceVariableName\n' +
      '        unique_extension_dir = [source.extension_dir_name, File.basename(full_gem_path)].uniq.join("-")\n'
  );
  expect(await formatFixture('puppet-resource.rb')).toContain(
    'elsif argtype.is_a?(Puppet::Type)\n      [argtype.class.name, argtype.title]\n' +
      '    else  raise ArgumentError, _("No title provided and %{type} is not a valid resource reference") % { type: argtype.inspect } # rubocop:disable Lint/ElseLayout'
  );
});

test('keeps an interpolated call flat', async () => {
  const output = await formatFixture('rubygems-installer_uninstaller_utils.rb');
  expect(output).toContain('#{Pathname.new(plugin).relative_path_from(Pathname.new(plugins_dir))}');
});

test('wraps a list of values that has a trailing RDoc modifier', async () => {
  const names = ['a', 'b', 'c', 'd'].map((letter) => `:${letter.repeat(30)}`);
  expect(await format(`NAMES = [${names.join(', ')}].freeze # :nodoc:\n`)).toBe(
    `NAMES = [\n${names.map((name) => `  ${name},\n`).join('')}].freeze # :nodoc:\n`
  );
});

test('breaks the arguments of a long command, yield and assignment', async () => {
  // Ruby's parse.y parser rejects a comma after the last argument of `yield`.
  const expected = `notify_every_customer "The first argument of a command that has no parentheses",
  "The second argument, which does not depend on the name of the command"
FileUtils.rm_f Gem::Util.glob_files_in_dir(
  "#{specification.name}#{Gem.plugin_suffix_pattern}",
  directory_of_the_plugins
)
yield(
  "The name in #{entry.path_for_printing} must be '#{base_name_of_the_container}' (is '#{object["containername"]}')"
)
MESSAGE =
  "${'fills the line exactly '.repeat(5)}!"
`;
  expect(await format(expected)).toBe(expected);
  expect(await format(expected.replaceAll(/(?<=[(=,])\n */g, ' '))).toBe(expected);
});

test('formats a rescue with only a semicolon', async () => {
  expect(await formatFixture('net-protocol.rb')).toContain('rescue EOFError\n      end');
});

test('keeps parentheses needed by a negated command and removes them from a new block statement', async () => {
  expect(await formatFixture('eri-tasks.rb')).toContain('.is_vented = (\n          ![');
  expect(await formatFixture('redmine-search_helper.rb')).toContain('unless links.empty?\n      "<ul>".html_safe +');
});

async function formatFixture(file: string): Promise<unknown> {
  return format(readFileSync(path.join(import.meta.dirname, '..', 'fixtures', 'oss', file), 'utf8'));
}
