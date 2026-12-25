interface Texts {
    default String m(String... values) {
        return "Texts";
    }
}

abstract class Sequences {
    public String m(String[] values) {
        return "Sequences(String[])";
    }

    public String m(CharSequence... values) {
        return "Sequences(CharSequence...)";
    }
}

abstract class Middle extends Sequences {
    public abstract String m(String[] values);
}

abstract class Both extends Middle implements Texts {
}

public class DefaultBesideAbstract extends Both {
    public String m(String[] values) {
        return "own";
    }

    public static void main(String[] args) {
        Both both = new DefaultBesideAbstract();
        System.out.println(both.m("x", "y"));
    }
}
