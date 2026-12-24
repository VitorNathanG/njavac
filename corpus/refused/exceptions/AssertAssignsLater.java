public class AssertAssignsLater {
    public static void main(String[] args) {
        int value;
        assert (value = args.length) == 0;
        System.out.println(value); // error: NJS0001
    }
}
