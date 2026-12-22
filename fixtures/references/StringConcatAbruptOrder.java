public class StringConcatAbruptOrder {
    static String first() {
        System.out.println("left-side-effect");
        return "L";
    }

    static String second() {
        System.out.println("right-side-effect");
        return "R";
    }

    public static void main(String[] args) {
        String s = "a" + first() + ("" + 1 / 0) + second();
        System.out.println(s);
    }
}
