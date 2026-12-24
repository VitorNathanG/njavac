public class MixedOperandsOfArgument {
    static String select(Object o, Integer i) {
        return "Object, Integer";
    }

    static String select(Comparable c, int i) {
        return "Comparable, int";
    }

    public static void main(String[] args) {
        Integer i = 1;
        System.out.println(select(args.length == 0 ? 1 : true, i)); // error: NJS0001
    }
}
