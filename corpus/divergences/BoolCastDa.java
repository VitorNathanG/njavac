public class BoolCastDa {
    public static void main(String[] args) {
        boolean r = false;
        int x;
        if ((boolean)(r && false)) {
        } else {
            x = 1;
        }
        System.out.println(x); // error: NJS0001
    }
}
