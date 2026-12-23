public class LibraryObjects {
    static StringBuilder log = new StringBuilder("log");
    final StringBuilder own = new StringBuilder(16);
    Integer[] numbers = {Integer.valueOf(3), null};

    static StringBuilder note(String text) {
        return log.append(':').append(text);
    }

    static String kind(Object value) {
        return "Object " + value;
    }

    static String kind(Number value) {
        return "Number " + value;
    }

    static String kind(Integer value) {
        return "Integer " + value;
    }

    static String all(Object[] values) {
        return values.length + " " + values[0];
    }

    LibraryObjects add(int count) {
        for (int i = 0; i < count; i++) {
            own.append(i).append(i % 2 == 0 ? ',' : ';');
        }
        return this;
    }

    public static void main(String[] args) {
        StringBuilder b = new StringBuilder();
        System.out.println(b.isEmpty() + " " + b.length());
        b.append(1).append('c').append(2L).append(3.5f).append(true).append("text");
        b.append(new char[] {'x', 'y'}).append(b.length());
        System.out.println(b);
        System.out.println(b.isEmpty() + " " + b.length() + " " + b.charAt(1));
        b.setLength(3);
        b.insert(0, "in").reverse();
        System.out.println(b.toString() + b.indexOf("n"));
        System.out.println(new LibraryObjects().add(4).own);

        String s = "Hello, World";
        System.out.println(s.length() + s.substring(7) + s.substring(0, 5).toUpperCase());
        System.out.println(s.charAt(4) + s.indexOf('o') + s.indexOf("o", 5) + s.lastIndexOf('o'));
        System.out.println(s.compareTo("Help") + " " + "a".compareTo("b") + " " + s.isEmpty());
        System.out.println(s.contains("World") + " " + s.startsWith("He") + s.endsWith(b.toString()));
        System.out.println(s.replace('l', 'L') + s.replace("World", "you") + "  x ".trim());
        System.out.println("ab".concat("cd").repeat(2) + "a,b".split(",").length);
        System.out.println("A".equalsIgnoreCase("a") + " " + s.toString().hashCode());
        char[] chars = s.toCharArray();
        System.out.println(chars.length);
        System.out.println(new String(chars, 7, 5) + new String() + new String("copy"));
        System.out.println("x" == new String("x"));
        System.out.println(String.format("%s-%s", new Object[] {"a", s}));
        System.out.println(Thread.currentThread().getState().name().length());

        Integer i = Integer.valueOf(5);
        Number n = i;
        Object o = n;
        System.out.println(kind(i) + ", " + kind(n) + ", " + kind(o) + ", " + kind(s));
        System.out.println(n.doubleValue() + i.byteValue());
        System.out.println(all(new LibraryObjects().numbers) + " " + all(new Long[] {null}));
        System.out.println(new LibraryObjects().numbers[1] == null);
        Number[] many = new Integer[] {i, i};
        many[1] = null;
        System.out.println(many.length + " " + many[0] + many[1]);

        note("a").append(note("b").length());
        System.out.println(log);
        RuntimeException e = new IllegalStateException("message", new Error("cause"));
        System.out.println(e.getMessage() + " " + e.getCause() + " " + e);
        Throwable t = e.getCause();
        System.out.println(t.getMessage().length());
        Thread main = Thread.currentThread();
        System.out.println(main.getName() + " " + main.isAlive());
        new Object().equals(new Thread());
    }
}
