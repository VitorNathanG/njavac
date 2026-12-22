public class ObjectNullCallAfterArguments {
    static int arg(int x) {
        System.out.println("arg " + x);
        return x;
    }

    private void call(int a, int b) {
        System.out.println("called");
    }

    public static void main(String[] args) {
        ObjectNullCallAfterArguments n = null;
        n.call(arg(1), arg(2));
    }
}
