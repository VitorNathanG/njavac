public class BoxedBoolCastDa {
    public static void main(String[] args) {
        boolean r = false;
        int x;
        if ((Boolean) (r && false)) {
        } else {
            x = 1;
        }
        System.out.println(x); // error: NJS0001
    }
}
