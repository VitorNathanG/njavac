public class BoxedArguments {
    static StringBuilder log = new StringBuilder();

    static String kind(Object o) {
        return o instanceof Integer ? "Integer " + o
            : o instanceof Long ? "Long " + o
            : o instanceof Character ? "Character " + o
            : o instanceof Double ? "Double " + o
            : "" + o;
    }

    static String select(long l) {
        return "long " + l;
    }

    static String select(Integer i) {
        return "Integer " + i;
    }

    static String select(Object o) {
        return "Object " + kind(o);
    }

    static String wide(long l, Double d, double e, Object o, int i) {
        return l + " " + d + " " + e + " " + kind(o) + " " + i;
    }

    static Integer value(int i) {
        log.append(i).append(' ');
        return i;
    }

    static Integer none() {
        log.append("none ");
        return null;
    }

    static String flags(long l, Object o, boolean b) {
        return l + " " + o + " " + b;
    }

    static int sum(int a, int b, int c) {
        return a + b + c;
    }

    interface Shape {
        String scale(double by);

        default String twice() {
            return scale(Integer.valueOf(2));
        }
    }

    static class Square implements Shape {
        Long side;

        Square(Long side) {
            this.side = side;
        }

        Square(int side, Object label) {
            this((long) side);
            log.append(label).append(' ');
        }

        public String scale(double by) {
            return "" + side * by;
        }

        private String hiddenScale(Integer by) {
            return "" + side * by;
        }

        public boolean equals(Object o) {
            return o instanceof Long && (long) (Long) o == side;
        }
    }

    static class Named extends Square {
        Named(Integer side) {
            super(side, 'n');
        }

        public String scale(double by) {
            return "named " + super.scale(Integer.valueOf(3)) + " " + by;
        }

        class Outer {
            String scale(Integer by) {
                return Named.super.scale(by);
            }
        }
    }

    public static void main(String[] args) {
        Integer five = 5;
        System.out.println(select(1));
        System.out.println(select(five));
        System.out.println(select('c'));
        System.out.println(select(1.5));
        System.out.println(kind((1)));
        System.out.println(wide(five, 2.5, five, 7L, five));
        Boolean set = true;
        System.out.println(flags(1, args.length < five, set));
        System.out.println(sum(value(1), value(2), value(3)));
        try {
            sum(value(4), none(), value(5));
        } catch (NullPointerException e) {
            log.append("null ");
        }
        System.out.println(log);

        Shape shape = new Square(6L);
        System.out.println(shape.scale(five));
        System.out.println(shape.twice());
        System.out.println(new Square(five, 1).scale(1));
        System.out.println(new Named(8).scale(five));
        System.out.println(new Square(9L).hiddenScale(2));
        System.out.println(shape.equals(6L));
        System.out.println(shape.equals(6));
        System.out.println(new int[1].equals(1));
        System.out.println(new Named(8).new Outer().scale(five));
        System.out.println(new StringBuilder(five).append(five));

        StringBuilder text = new StringBuilder();
        Character letter = 'x';
        text.append(letter).append(five).insert(0, five);
        text.setLength(Integer.valueOf(2));
        System.out.println(text);
        System.out.println("abcdef".charAt(five));
        System.out.println("abcdef".substring(five));
        System.out.println(Math.max(five, 7L));
        System.out.println(five.equals(5));
        System.out.println(five.compareTo(6));
        System.out.println(log);
    }
}
