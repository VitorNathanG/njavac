public class ClassesOverloadAccess {
    public static void main(String[] args) {
        System.out.println(OverloadTarget.pick(1) + " " + OverloadTarget.pickHere());
        System.out.println(new OverloadTarget(1).made + " " + OverloadTarget.make().made);
        OverloadTarget target = new OverloadTarget(2L);
        System.out.println(target.pick("text", 1) + " " + target.clone(1) + " " + target.clone());
        System.out.println(target.equals(target) + " " + target.equals("text"));
    }
}

class OverloadTarget {
    String made;

    private OverloadTarget(int x) {
        made = "int";
    }

    OverloadTarget(long x) {
        made = "long";
    }

    static OverloadTarget make() {
        return new OverloadTarget(1);
    }

    private static String pick(int x) {
        return "private int";
    }

    static String pick(long x) {
        return "long";
    }

    static String pickHere() {
        return pick(1);
    }

    private String pick(String s, int x) {
        return "private String";
    }

    protected String pick(Object o, long x) {
        return "Object";
    }

    protected Object clone() {
        return "copy";
    }

    int clone(int x) {
        return x;
    }

    boolean equals(OverloadTarget other) {
        return false;
    }

    public boolean equals(Object other) {
        return true;
    }
}
