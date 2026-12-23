;
class WithoutPublicHelper {
    String text = "helper";
};;
class ClassesWithoutPublic {
    public static void main(String[] args) {
        System.out.println(new WithoutPublicHelper().text + new WithoutPublicEmpty().equals(null));
    }
}
;
class WithoutPublicEmpty {}
;
