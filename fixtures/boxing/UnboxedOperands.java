public class UnboxedOperands {
    static StringBuilder log = new StringBuilder();

    static Integer value(int i) {
        log.append(i).append(' ');
        return i;
    }

    // An operand is unboxed before the next one is evaluated.
    static void unboxNull(int test) {
        Integer none = null;
        int[] array = new int[1];
        try {
            switch (test) {
                case 0:
                    System.out.println(none + value(5));
                    break;
                case 1:
                    none += value(6);
                    break;
                case 2:
                    array[none] = value(7);
                    break;
                default:
                    System.out.println(value(8) < none);
            }
        } catch (NullPointerException e) {
            log.append("null ");
        }
    }

    public static void main(String[] args) {
        Byte b = 3;
        Short s = 4;
        Character c = 'c';
        Integer i = 1000;
        Long l = 1L << 40;
        Float f = 1.5f;
        Double d = -0.0;
        Boolean t = true;
        Boolean n = false;

        System.out.println(b + s);
        System.out.println(c + i);
        System.out.println(l - i);
        System.out.println(i * f);
        System.out.println(d / b);
        System.out.println(i % s);
        System.out.println(l >>> b);
        System.out.println(b << l);
        System.out.println(i & 24 | c ^ s);
        System.out.println(-b);
        System.out.println(+c);
        System.out.println(~l);
        System.out.println(-d);
        System.out.println(t & n);
        System.out.println(t | n);
        System.out.println(t ^ true);

        System.out.println(i < l);
        System.out.println(c >= 99);
        System.out.println(d == 0);
        System.out.println(i == 1000);
        System.out.println(1000L == i);
        System.out.println(c != 'c');
        System.out.println(t == true);
        System.out.println(t != n);
        Integer same = 1000;
        System.out.println(i == same);
        System.out.println(i <= same && i >= same);
        System.out.println(i != null);

        int[] array = {10, 20, 30, 40, 50, 60};
        System.out.println(array[b] + array[s]);
        array[b] = i;
        array[s] += i;
        System.out.println(array[3] + array[4]);
        int[][] grid = new int[b][s];
        System.out.println(grid.length + " " + grid[0].length);

        System.out.println(value(1) + value(2) * value(3) - value(4));
        for (int test = 0; test < 4; test++) {
            unboxNull(test);
        }
        System.out.println(log);

        // Concatenation does not unbox.
        Integer none = null;
        String text = "a" + none + c + t;
        text += none;
        text += i + i;
        System.out.println(text);
        System.out.println(c + "" + c);
    }
}
