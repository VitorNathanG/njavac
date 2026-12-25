import capture.Picker;

public class LowerBoundBesideNumber {
    public static void main(String[] args) {
        Integer five = 5;
        System.out.println(Picker.of().single(five));
        System.out.println(Picker.of().pick(five)); // error: NJS0001
    }
}
