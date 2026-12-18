use super::*;
use crate::folder_map::{Request,Report};
pub(super) struct State {
    pub mode:usize,pub use_scope:bool,pub busy:bool,pub cancelled:bool,pub task_id:u64,
    pub status:String,pub error:Option<String>,pub report:Option<Report>,
    pub pending_signature:Option<String>,pub result_signature:Option<String>,
    pub pivot:usize,pub overall:bool,
}
impl Default for State {fn default()->Self{Self{mode:0,use_scope:true,busy:false,cancelled:false,task_id:0,status:String::new(),error:None,report:None,pending_signature:None,result_signature:None,pivot:0,overall:false}}}
impl App {
    pub(super) fn folder_request(&self,ctx:&egui::Context)->Request{
        let selected=ctx.data(|d|d.get_temp::<usize>(egui::Id::new("location-map-selection"))).unwrap_or(self.folder_tree.roots.first().copied().unwrap_or(0));
        let base=self.folder_tree.folders.get(selected).map(|f|f.path.clone());
        let mut query=self.q.clone();query.roots=self.scope.iter().map(PathBuf::from).collect();query.excluded_roots=self.excluded_scope.iter().map(PathBuf::from).collect();query.composition=Some(self.composition.clone());query.set_content_level(self.gui.content_level());
        query.ignore_useless_pages = self.gui.ignore_useless_pages;
        if !self.folder_map.use_scope{query.roots.clear();query.excluded_roots.clear();query.only_folder=None;query.included_pdfs.clear();query.excluded_pdfs.clear();}
        if self.folder_map.mode!=2{query.text.clear();query.negative.clear();query.image=None;query.ignore_image=None;query.composition=None;}
        Request{mode:if self.folder_map.mode==2{"search"}else{"similarity"}.into(),base,query,expected_generation:(self.catalog_generation>0).then(||self.catalog_generation.to_string())}
    }
}
